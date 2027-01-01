#!/usr/bin/env bash
# komodo's GPS started by hand under ferros (docs/GPS.md "komodo's KEPLER: the session runs under ferros"): until the kernel starts it itself, init's modem driver is ended and spawned again with the GNSS firmware window, then the GPS driver with komodo's interrupt line.
# Usage, two steps, FERROS_PORT and FERROS_DEV_KEY set: `tools/komodo-gps.sh modem`, then once the console says the modem's INIT_END, `tools/komodo-gps.sh gps [session file]` (a session file is stored as the vault's `gps.kepler.session` first; the firmware and configuration must be in the vault as `gps.kepler` and `gps.kepler.cfg`).
# Two steps because the GPS driver boots the core thru the modem driver: started before the modem's CP is up, it sat without a word (2027-01-01).
set -uo pipefail
cd "$(dirname "$0")/.."
: "${FERROS_PORT:?set it to the USB port of the device}" "${FERROS_DEV_KEY:?set it to the development key, or the bridge signs with the ferros key}"
B=target/debug/ferros-bridge
R=target/el0/aarch64-unknown-none/release
case ${1:-} in
modem)
    aarch64-linux-gnu-objcopy -O binary "$R/modem" "$R/modem.bin" || exit 1
    # `rmnet` op 5: the modem driver ends itself, and nothing starts it again.
    timeout 60 "$B" spawn "$R/rmnetctl.bin" 05 --name rmnetctl --use rmnet >/dev/null 2>&1
    HW=""
    for h in pcie0-elbi pcie0-soc pcie0-pcs pcie0-udbg pcie0-phy pcie0-dbi pcie0-cfg pcie0-mem cmu-hsi1 hsi1-sysreg gpio-hsi1 sysmmu-hsi1 s2mpu-hsi1 gpio-alive pmu; do HW="$HW --hw $h"; done
    # The modem driver's slots in its own order: its partitions, then `cell` (25), the GNSS window (26), its vault scope.
    timeout 90 "$B" spawn "$R/modem.bin" --name modem --serve rmnet $HW --dma modem-pktproc --dma modem-ipc --dma modem-msi --part modem_a --part efs --part persist --part modem_userdata --part vendor_a --serve cell --dma modem-gnss --store modem >/dev/null 2>&1 ;;
gps)
    aarch64-linux-gnu-objcopy -O binary "$R/gnss_kepler" "$R/gnss_kepler.bin" || exit 1
    if [ -n "${2:-}" ]; then timeout 120 "$B" store put gps.kepler.session "@$2" 2>&1 | tail -1; fi
    timeout 30 "$B" diag "kill kepler" >/dev/null 2>&1
    timeout 90 "$B" spawn "$R/gnss_kepler.bin" 01 --name kepler --serve gps --hw usi3-spi --hw gpio-far-alive --hw gpio-gpp0 --hw gpio-hsi2 --store gps --power gps --irq gps-host-req-komodo --use udp --use rmnet >/dev/null 2>&1 ;;
*) echo "usage: $0 modem | gps [session file]" >&2; exit 1 ;;
esac
