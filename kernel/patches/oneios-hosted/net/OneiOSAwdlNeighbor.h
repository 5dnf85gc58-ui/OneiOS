// SPDX-License-Identifier: BSD-2-Clause-Patent
//
// Ported from brunostjohn/ios-on-switch-lmao (drivers/SwitchWLAN/SwitchWLANAwdlNeighbor.h, BSD-2-Clause-Patent) for
// OneiOS (Galaxy S24 Ultra SM-S928B, iOS 27).
#ifndef ONEIOS_AWDL_NEIGHBOR_H
#define ONEIOS_AWDL_NEIGHBOR_H

#include <stdint.h>
#include <net/kpi_interface.h>

#ifdef __cplusplus
extern "C" {
#endif

// Install (present != 0) or remove (present == 0) an AWDL peer's ND6ALT neighbor entry on awdl0 via
// ifnet_notice_node_presence / ifnet_notice_node_absence and verify the resulting route.
int oneios_awdl_neighbor_update(ifnet_t ifp, const uint8_t address[6], int present, int8_t rssi,
                                uint32_t *route_flags);

// Replace awdl0's IPv6 link-local address after an unsolicited link-layer address change (e.g. adopting Wonder's
// PASSTHRU vdev MAC) so XNU accepts peer TCP/IPv6 connections to the new EUI-64 fe80:: address and mDNSResponder /
// wifip2pd receive RTM_DELADDR + RTM_NEWADDR / KEV_INET6_NEW_LL_ADDR.
int oneios_awdl_refresh_linklocal(ifnet_t ifp);

#ifdef __cplusplus
}
#endif

#endif
