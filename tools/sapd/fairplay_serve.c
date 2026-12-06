// SPDX-License-Identifier: MIT
/*
 * liboneios-fairplay.dylib: fast-fail MIG responder for fairplayd.H2 on hosted iOS boots.
 *
 * Why: on a SEP-less hosted boot, Apple's fairplayd.H2 exits 0 immediately and launchd respawns it
 * every 10 seconds while keeping its MachService ports alive. Every client calling FairPlay over
 * Mach (AppleMediaServices' _AMSFairPlayGetDeviceType, Swift AMS, Weather, App Store, Music)
 * queues a synchronous MIG RPC on launchd's port and blocks forever.
 *
 * Patterned after hakios's inject_fairplay.c serve mode (oosexgang/hakios-xnu-kernel, MIT): inside
 * fairplayd.H2, check in to the FairPlay MachServices and reply to every MIG routine with a
 * standard MIG error reply (RetCode = KERN_FAILURE, msgh_id = request id + 100). Clients get an
 * immediate error instead of hanging forever, launchd stops the respawn loop, and AMS proceeds to
 * its bag fetch and Mescal signing (which libhakios-mescal.dylib delegates to local sapd).
 *
 * No private framework imports, no hardcoded shared-cache offsets, no content decryption.
 * Set ONEIOS_FP_WATCH_ONLY=1 in fairplayd.H2's environment to opt out of serve mode.
 */
#include <dispatch/dispatch.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <os/log.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern mach_port_t bootstrap_port;
extern kern_return_t bootstrap_check_in(mach_port_t bp, const char *service_name, mach_port_t *server_port);

typedef struct {
	mach_msg_header_t Head;
	NDR_record_t NDR;
	kern_return_t RetCode;
} oneios_mig_reply_error_t;

typedef struct {
	const char *name;
	mach_port_t port;
} fairplay_port_ctx_t;

static void
say(const char *format, ...)
{
	char line[320];
	va_list ap;
	int n, fd;

	va_start(ap, format);
	n = vsnprintf(line, sizeof(line), format, ap);
	va_end(ap);
	if (n <= 0) {
		return;
	}
	if (n > (int)sizeof(line) - 1) {
		n = (int)sizeof(line) - 1;
	}
	os_log_with_type(OS_LOG_DEFAULT, OS_LOG_TYPE_DEFAULT, "%{public}s", line);
	fd = open("/dev/console", O_WRONLY | O_NOCTTY);
	if (fd >= 0) {
		(void)write(fd, line, (size_t)n);
		close(fd);
	}
}

/*
 * Serve a single FairPlay MachService port directly with mach_msg().
 *
 * Why one thread per port instead of a Mach port set: Apple's Protobox sandbox for fairplayd.H2
 * denies Mach trap 20 (_kernelrpc_mach_port_move_member_trap), which silently leaves a port set
 * empty while launchd's checked-in receive ports sit unread and every AMS client hangs forever.
 * Receiving directly on each checked-in port avoids port-set manipulation completely.
 */
static void *
serve_one_port(void *arg)
{
	fairplay_port_ctx_t ctx = *(const fairplay_port_ctx_t *)arg;
	unsigned long handled = 0;

	say("oneios-fairplay-stub: serving %s (port %#x) directly with fast-fail MIG errors\n",
	    ctx.name, (unsigned)ctx.port);

	for (;;) {
		union {
			mach_msg_header_t Head;
			unsigned char space[8192];
		} req;
		kern_return_t kr = mach_msg(&req.Head, MACH_RCV_MSG, 0, sizeof(req), ctx.port,
		    MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL);

		if (kr != KERN_SUCCESS) {
			if (handled < 32) {
				say("oneios-fairplay-stub: %s mach_msg recv failed %#x\n", ctx.name, kr);
			}
			continue;
		}
		int id = req.Head.msgh_id;
		mach_port_t reply = req.Head.msgh_remote_port;
		handled++;
		if (MACH_PORT_VALID(reply)) {
			oneios_mig_reply_error_t rep;

			memset(&rep, 0, sizeof(rep));
			rep.Head.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_MOVE_SEND_ONCE, 0);
			rep.Head.msgh_size = sizeof(rep);
			rep.Head.msgh_remote_port = reply;
			rep.Head.msgh_local_port = MACH_PORT_NULL;
			rep.Head.msgh_voucher_port = MACH_PORT_NULL;
			rep.Head.msgh_id = id + 100;
			rep.NDR = NDR_record;
			rep.RetCode = KERN_FAILURE;
			kr = mach_msg(&rep.Head, MACH_SEND_MSG, sizeof(rep), 0, MACH_PORT_NULL,
			    MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL);
			if (handled <= 32 || (handled % 100) == 0) {
				say("oneios-fairplay-stub: %s MIG id %d -> KERN_FAILURE (send %#x, total %lu)\n",
				    ctx.name, id, kr, handled);
			}
		} else if (handled <= 32) {
			say("oneios-fairplay-stub: %s MIG id %d had no reply port (total %lu)\n",
			    ctx.name, id, handled);
		}
	}
	return NULL;
}

typedef void *oneios_xpc_object_t;
typedef void *oneios_xpc_type_t;
typedef void (^oneios_xpc_handler_t)(oneios_xpc_object_t);

static void
start_xpc_fast_fail(void)
{
	typedef oneios_xpc_object_t (*create_fn_t)(const char *, dispatch_queue_t, uint64_t);
	typedef void (*set_handler_fn_t)(oneios_xpc_object_t, oneios_xpc_handler_t);
	typedef void (*conn_op_fn_t)(oneios_xpc_object_t);
	typedef oneios_xpc_type_t (*get_type_fn_t)(oneios_xpc_object_t);

	create_fn_t fn_create = (create_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_create_mach_service");
	set_handler_fn_t fn_set_handler = (set_handler_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_set_event_handler");
	conn_op_fn_t fn_resume = (conn_op_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_resume");
	conn_op_fn_t fn_cancel = (conn_op_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_cancel");
	get_type_fn_t fn_get_type = (get_type_fn_t)dlsym(RTLD_DEFAULT, "xpc_get_type");
	oneios_xpc_type_t type_conn = dlsym(RTLD_DEFAULT, "_xpc_type_connection");

	if (!fn_create || !fn_set_handler || !fn_resume || !fn_cancel || !fn_get_type || !type_conn) {
		return;
	}
	static oneios_xpc_object_t listener;
	dispatch_queue_t q = dispatch_queue_create("com.oneios.fairplay.xpc", DISPATCH_QUEUE_SERIAL);
	/* XPC_CONNECTION_MACH_SERVICE_LISTENER == (1 << 0) */
	listener = fn_create("com.apple.fairplayd.xpc", q, 1ULL);
	if (listener == NULL) {
		return;
	}
	fn_set_handler(listener, ^(oneios_xpc_object_t event) {
		if (event != NULL && fn_get_type(event) == type_conn) {
			fn_set_handler(event, ^(__unused oneios_xpc_object_t msg) {});
			fn_resume(event);
			fn_cancel(event);
		}
	});
	fn_resume(listener);
	say("oneios-fairplay-stub: rejecting peers on com.apple.fairplayd.xpc (fast-fail)\n");
}

static void
fairplay_serve(void)
{
	static const char *const services[] = {
		"com.apple.fairplayd",
		"com.apple.fairplayd.versioned",
	};
	static fairplay_port_ctx_t active[sizeof(services) / sizeof(services[0])];
	size_t checked = 0;

	for (size_t i = 0; i < sizeof(services) / sizeof(services[0]); ++i) {
		mach_port_t sp = MACH_PORT_NULL;
		kern_return_t kr = bootstrap_check_in(bootstrap_port, services[i], &sp);

		if (kr == KERN_SUCCESS && MACH_PORT_VALID(sp)) {
			active[checked].name = services[i];
			active[checked].port = sp;
			checked++;
			say("oneios-fairplay-stub: checked in to %s (port %#x)\n",
			    services[i], (unsigned)sp);
		} else {
			say("oneios-fairplay-stub: bootstrap_check_in(%s) failed %#x\n", services[i], kr);
		}
	}
	if (checked == 0) {
		say("oneios-fairplay-stub: checked in to no FairPlay service; letting fairplayd run\n");
		return;
	}
	say("oneios-fairplay-stub: serving %zu FairPlay MachService(s) with fast-fail MIG errors (direct per-port)\n",
	    checked);
	start_xpc_fast_fail();

	for (size_t i = 0; i + 1 < checked; ++i) {
		pthread_t tid;
		int err = pthread_create(&tid, NULL, serve_one_port, &active[i]);
		if (err != 0) {
			say("oneios-fairplay-stub: pthread_create(%s) failed %d\n", active[i].name, err);
		} else {
			pthread_detach(tid);
		}
	}
	serve_one_port(&active[checked - 1]);
}

__attribute__((constructor))
static void
oneios_fairplay_stub_init(void)
{
	const char *name = getprogname();

	if (name == NULL || strncmp(name, "fairplayd", 9) != 0) {
		return;
	}
	if (getenv("ONEIOS_FP_WATCH_ONLY") != NULL) {
		say("oneios-fairplay-stub: opt-out (ONEIOS_FP_WATCH_ONLY); letting %s run\n", name);
		return;
	}
	say("oneios-fairplay-stub: loaded in %s, entering fast-fail MIG serve loop\n", name);
	fairplay_serve();
}
