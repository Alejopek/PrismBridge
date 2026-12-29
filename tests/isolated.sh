#!/usr/bin/env bash
# Run from the repository root, e.g. tests/isolated.sh test --test reliability
set -euo pipefail
exec unshare -rn bash -euc '
    ip link set lo up
    ip link add lan0 type dummy
    ip addr add 10.9.0.1/24 dev lan0
    ip link set lan0 up multicast on
    ip route add 224.0.0.0/4 dev lan0
    unset DBUS_SESSION_BUS_ADDRESS
    export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2
    exec cargo "$@"
' bash "$@"
