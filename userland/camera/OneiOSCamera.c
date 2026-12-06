/*
 * SPDX-License-Identifier: MIT
 *
 * OneiOSCamera: the capture plug-in's log, off switch and load report. The plug-in is one dylib that iOS 27's
 * CMCapture loads itself, as /System/Library/MediaCapture/H9ISP.mediacapture, when its probe finds the kernel's
 * AppleH9CamIn (drivers/camera/OneiOSCameraService.cpp; README.md has the whole route). The device it makes:
 * OneiOSCaptureDevice.c.
 *
 * Before 2026-11-12 this file replaced +[BWFigCaptureDeviceVendor sharedCaptureDeviceVendor] (HakiOS's route on
 * iOS 16, where nothing loaded a plug-in by itself). iOS 27 does not need that: the vendor takes the create function
 * from the plug-in it loads (FigCaptureGetCaptureDeviceCreateFunction). The only CMCapture overrides installed here
 * are the ANE-only SmartStyle/TextureStyle capability gates (oneios_camera_disable_ane_smartstyle), because V54's
 * sealed AVCaptureSession.plist enables SmartStyleRenderingVersion=1 / SmartStyleRenderingSupported=true and causes
 * FigCaptureCameraSourcePipeline to attach BWSmartStyleLearningNode, which fails _initVMRefinerInference with
 * preparationStatus=-31701 (no Apple Neural Engine on Galaxy S24 Ultra).
 *
 * Files it reads: /private/var/oneios/camera/off (exists: no device). Log: oneios_camera_say().
 */
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <os/log.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/sysctl.h>
#include <unistd.h>
#include "OneiOSCamera.h"

#define OFF_FILE "/private/var/oneios/camera/off"
#define LOG_FILE "/private/var/oneios/log/camera.log"

void
oneios_camera_say(const char *fmt, ...)
{
	static int console = -2;
	static bool log_denied;
	char line[512];
	va_list ap;
	int n;
	FILE *f;

	n = snprintf(line, sizeof(line), "ONEIOS CAMERA: ios: %s[%d]: ", getprogname(), (int)getpid());
	va_start(ap, fmt);
	vsnprintf(line + n, sizeof(line) - (size_t)n - 1, fmt, ap);
	va_end(ap);
	os_log(OS_LOG_DEFAULT, "%{public}s", line);
	if (console == -2) {
		console = open("/dev/console", O_WRONLY | O_NOCTTY | O_CLOEXEC);
	}
	n = (int)strlen(line);
	line[n++] = '\n';
	line[n] = 0;
	if (console >= 0) {
		(void)write(console, line, (size_t)n);
	}
#ifdef ONEIOS_CAMERA_SAY_STDERR
	(void)write(2, line, (size_t)n);        /* the host tests */
#endif
	if (!log_denied) {
		if ((f = fopen(LOG_FILE, "a")) != NULL) {
			fputs(line, f);
			fclose(f);
		} else if (errno == EPERM || errno == EACCES) {
			log_denied = true;
		}
	}
}

bool
oneios_camera_off(void)
{
	static bool said;
	bool off = access(OFF_FILE, F_OK) == 0;

	if (off && !said) {
		said = true;
		oneios_camera_say("%s exists: off, no device", OFF_FILE);
	}
	return off;
}

typedef void (*oneios_objc_imp_t)(void);

static int
oneios_ret_zero_int(void *self, void *cmd)
{
	(void)self;
	(void)cmd;
	return 0;
}

static bool
oneios_ret_false_bool(void *self, void *cmd)
{
	(void)self;
	(void)cmd;
	return false;
}

static bool
smartstyle_forced_on(void)
{
	char args[1024] = { 0 };
	size_t size = sizeof(args) - 1;

	return sysctlbyname("kern.bootargs", args, &size, NULL, 0) == 0 && strstr(args, "oneios-camera-smartstyle=1") != NULL;
}

/*
 * Disable ANE-dependent SmartStyle / TextureStyle capability getters in CMCapture inside cameracaptured.
 *
 * Boot13 (iOS 27.2.1 24B156 on S24 Ultra) showed FigCaptureCameraSourcePipeline passing BWMultiStreamCameraSourceNode
 * on both Back (format 19) and Front (format 34), then failing graph build 188/188 times inside
 * BWSmartStyleLearningNode._initVMRefinerInference (BWInferenceTypeVMRefiner preparationStatus=-31701 ->
 * BWSmartStyleLearningNode.m:476 err=-12780 -> FigCaptureCameraSourcePipeline.m:8833/8173/6465/583 err=-12786)
 * because S24 Ultra has no Apple Neural Engine (ANEServicesDeviceOpen failed: 0x8).
 *
 * V54's sealed AVCaptureSession.plist sets SmartStyleRenderingVersion=1 and SmartStyleRenderingSupported=true with no
 * FigCaptureStream/FigCaptureDevice property override. Replacing these capability getters via libobjc (resolved through
 * dlsym so no extra link dependency is added) causes _captureSession_buildGraphWithConfiguration and
 * _captureSession_createCameraSourcePipelineConfigurationFromParsedConfiguration to leave smartStyleLearningEnabled=NO
 * (skipping BWSmartStyleLearningNode, BWSmartStyleApplyNode, and PhotonicEngine SmartStyle renderers) while keeping
 * Photo/Video preview and still capture working on both rear and front cameras.
 */
void
oneios_camera_disable_ane_smartstyle(void)
{
	static bool done;
	void *(*fn_get_class)(const char *);
	void *(*fn_sel_reg)(const char *);
	void *(*fn_get_method)(void *, void *);
	oneios_objc_imp_t (*fn_set_imp)(void *, oneios_objc_imp_t);
	static const struct {
		const char *cls;
		const char *sel;
		bool is_int;
	} hooks[] = {
		{ "FigCaptureSourceCommonSettings", "smartStyleRenderingVersion", true },
		{ "FigCaptureSourceCommonSettings", "textureStyleRenderingVersion", true },
		{ "FigCaptureSourceVideoFormat", "isSmartStyleRenderingSupported", false },
		{ "FigCaptureSourceVideoFormat", "isTextureStyleSupported", false },
		{ "FigCaptureSessionConfiguration", "smartStyleRenderingEnabled", false },
		{ "FigCaptureSessionConfiguration", "smartStyleReversibilityEnabled", false },
		{ "FigCaptureSessionConfiguration", "textureStyleEnabled", false },
		{ "FigCaptureSessionParsedConfiguration", "smartStyleRenderingEnabled", false },
		{ "FigCaptureSessionParsedConfiguration", "smartStyleReversibilityEnabled", false },
		{ "FigCaptureSessionParsedConfiguration", "textureStyleEnabled", false },
	};
	unsigned patched = 0;

	if (done || oneios_camera_off() || smartstyle_forced_on()) {
		return;
	}
	fn_get_class = dlsym(RTLD_DEFAULT, "objc_getClass");
	fn_sel_reg = dlsym(RTLD_DEFAULT, "sel_registerName");
	fn_get_method = dlsym(RTLD_DEFAULT, "class_getInstanceMethod");
	fn_set_imp = dlsym(RTLD_DEFAULT, "method_setImplementation");
	if (fn_get_class == NULL || fn_sel_reg == NULL || fn_get_method == NULL || fn_set_imp == NULL) {
		return;
	}
	for (size_t i = 0; i < sizeof(hooks) / sizeof(hooks[0]); i++) {
		void *cls = fn_get_class(hooks[i].cls);
		void *sel;
		void *m;

		if (cls == NULL) {
			continue;
		}
		sel = fn_sel_reg(hooks[i].sel);
		m = sel != NULL ? fn_get_method(cls, sel) : NULL;
		if (m != NULL) {
			(void)fn_set_imp(m, hooks[i].is_int ? (oneios_objc_imp_t)oneios_ret_zero_int
			                                    : (oneios_objc_imp_t)oneios_ret_false_bool);
			patched++;
		}
	}
	if (patched > 0) {
		done = true;
		oneios_camera_say("smartstyle: disabled ANE-only SmartStyle/TextureStyle on no-ANE host (%u/%zu methods)",
		    patched, sizeof(hooks) / sizeof(hooks[0]));
	}
}

__attribute__((constructor))
static void
oneios_camera_load(void)
{
	oneios_camera_say("loaded (H9ISPCaptureDeviceCreate for CMCapture's vendor)%s", access(OFF_FILE, F_OK) == 0 ? "; off" : "");
	oneios_camera_disable_ane_smartstyle();
}
