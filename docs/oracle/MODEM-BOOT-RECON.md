# Modem (Shannon S5300 "CP") cold boot over PCIe ch0: source recon

This is a source-only reading of the GPL modem interface driver, the Exynos PCIe RC driver, and the zuma/husky device tree for the build that ships on husky (`android-gs-shusky-6.1-android15-qpr2`).
Nothing here has been run or captured on hardware yet.
Where the source cannot settle a value, the doc says so and names the oracle capture that would settle it.

Sources (all under `/mnt/Harbor/ferros-ref`):
- `radio-s5300` is `kernel/google-modules/radio/samsung/s5300` at branch `android-gs-shusky-6.1-android15-qpr2` (commit 9b16eed).
- `kdev-zuma` and `kdev-shusky` are `kernel/devices/google/{zuma,shusky}` at the same branch; they hold the authoritative DTS and defconfig.
- `soc-gs-6.1` is a `git archive` extract of `kernel/google-modules/soc/gs` at the same branch (PCIe RC, PHY cal, PCIe IOMMU, PMU/SMC helpers).
- `soc-gs` (branch 5.15-qpr1) was used only to cross-check; its DTS differs from `kdev-zuma` only in `srinfo_offset`/`srinfo_size` and a few iod attrs.

Build facts that select the code paths: `shusky_defconfig` sets `SEC_MODEM_S5100`, `LINK_DEVICE_PCIE_IOMMU`, `LINK_DEVICE_PCIE_IOCC`, `CP_PKTPROC(_UL)`, and does not set `CP_WRESET_WA`, `CP_SECURE_BOOT`, `GS_S2MPU`, `MCU_IPC`, `BOOT_DEVICE_SPI` or `CP_BTL` (kdev-shusky/shusky_defconfig:1-13).
So the non-`CP_WRESET_WA` branches of `modem_ctrl_s5100.c` are the live ones, and no SMC is compiled into the modem driver's boot path.

## Hardware map

| Thing | Value | Source |
|---|---|---|
| CP IPC shared memory (`cp_rmem`, region IPC + GNSS_FW) | DRAM G#EA40_0000, size G#C0_0000 (IPC = first G#80_0000, GNSS_FW = next G#40_0000) | kdev-zuma/dts/zuma-rmem.dtsi:109-113, zuma-cp-s5300-sit.dtsi:478-540 |
| MSI / boot-register page (`cp_msi_rmem`) | DRAM G#F620_0000, size G#1000, uncached | zuma-rmem.dtsi:115-119 |
| Packet processor DL+UL (`cp_rmem_1`) | DRAM G#E800_0000, size G#200_0000 | zuma-rmem.dtsi:121-125 |
| AoC voice window (`cp_aoc_rmem`) | G#197F_D000, size G#3000 (not needed to boot) | zuma-rmem.dtsi:127-131 |
| PCIe ch0 ELBI / SOC / UDBG / PHY / SYSREG / DBI / PCS | G#1210_0000 / G#1211_0000 / G#1213_0000 / G#1214_0000 / G#1202_0000 / G#1240_0000 / G#1212_0000 | kdev-zuma/dts/zuma-pcie.dtsi:12-24 |
| PCIe ch0 config window | CPU G#40FF_E000, size G#2000 | zuma-pcie.dtsi:22 |
| PCIe ch0 memory window | CPU G#4000_0000 = bus G#14E0_0000, size G#FF_0000 | zuma-pcie.dtsi:40 |
| CP doorbell (EP BAR0 target) | bus G#14E6_0000 (`pci_db_addr`) | zuma-cp-s5300-sit.dtsi:30 |
| PCIe HSI1 SysMMU (stage 1) | G#1206_0000 | zuma-pcie.dtsi:60-72 |
| PCIe HSI1 S2MPU (stage 2, pKVM-owned on Android) | G#1209_0000 | zuma-s2mpu.dtsi:85-90 |
| PMU (ALIVE) base | G#1546_0000; PCIe ch0 `pmu-offset` G#3EC4 | zuma.dtsi:464, zuma-pcie.dtsi:56 |
| GPIO_ALIVE / GPIO_HSI1 controllers | G#154D_0000 / G#1204_0000 | soc-gs pinctrl-gs.c:216-224, 274-277 |

## 1. Power-on / reset of the CP

Probe (`s5100_get_pdata`, modem_ctrl_s5100.c:2048-2125) requests every CP GPIO by DT name, makes every `AP2CP_*` an output driven 0 and every `CP2AP_*` an input (line 2104); DT polarity flags (G#1) are ignored, levels below are raw pad levels.

| Driver name | DT property | Pad | Reg bank (CON at +0, DAT at +4) | Dir | Pinctrl |
|---|---|---|---|---|---|
| AP2CP_CP_PWR | gpio_ap2cp_cp_pwr_on | gph1-2 | G#1204_0020 | out | pud 0, pdn-con 3 |
| AP2CP_NRESET | gpio_ap2cp_nreset_n | gph1-7 | G#1204_0020 | out | pud 0, pdn-con 3 |
| AP2CP_CP_WRST_N | gpio_ap2cp_cp_wrst_n | gph1-1 | G#1204_0020 | out | pud 0, pdn-con 3 |
| AP2CP_AP_ACTIVE | gpio_ap2cp_pda_active | gph1-0 | G#1204_0020 | out | pud 0, pdn-con 3 |
| AP2CP_WAKEUP | gpio_ap2cp_wake_up | gph0-2 | G#1204_0000 | out | pud 0, pdn-con 3 |
| AP2CP_DUMP_NOTI | gpio_ap2cp_dump_noti | gph0-3 | G#1204_0000 | out | pud 0, pdn-con 3 |
| AP2CP_PM_WRST_N | gpio_ap2cp_pm_wrst_n | gpa0-2 | G#154D_0000 | out | func 1, pud 0 |
| CP2AP_CP_WRST_N | gpio_cp2ap_cp_wrst_n | gpa0-1 | G#154D_0000 | in | func 0, pud 0 |
| CP2AP_PS_HOLD | gpio_cp2ap_cp_ps_hold | gpa6-4 | G#154D_00A0 | in | pud 0 |
| CP2AP_WAKEUP | gpio_cp2ap_wake_up | gpa6-5 | G#154D_00A0 | in (EINT) | func G#F, pull-down |
| CP2AP_CP_ACTIVE ("PHONE_ACTIVE") | gpio_cp2ap_phone_active | gpa7-0 | G#154D_00C0 | in (EINT) | func G#F, pud 0 |
| PCIe PERST# (RC driver) | `gpios` of pcie@12100000 | gph0-0 | G#1204_0000 | out, init low | func 1, drv X4 |
| PCIe CLKREQ# | pinctrl `pcie0_clkreq` | gph0-1 | G#1204_0000 | func 2 | pud 3, drv X4 |

Pin sources: kdev-zuma/dts/zuma-board-cp-s5300-sit.dtsi:39-154 and zuma-pinctrl.dtsi pcie0_clkreq/pcie0_perst (soc-gs copy at lines 843-858).
`gpa3-0`/`gpa3-1` are a bit-banged SPMI bus to the S5910 RF clock buffer, used only by `power_shutdown_cp` (s5910 `seq` G#215=G#0F, wait 1000 ms, G#20E=G#04, G#240=G#10); no `on_seq` exists in the husky DT, so it plays no part in power-on.
No regulator, clock, PMIC or SMC call appears anywhere in the modem driver's power-on path; the CP's own PMIC is sequenced purely by the GPIOs.

`mif_gpio_set_value(gpio, level, ms)` waits `ms` only if the pad actually changed (modem_utils.c:612-641).
`power_on_cp` (modem_ctrl_s5100.c:992-1037), reached from `IOCTL_POWER_ON` (bootdump_io_device.c:151-157), does in order:
1. `clear_boot_stage`: write 0 to G#F620_0010 (`boot_stage`) (lines 968-990).
2. AP2CP_AP_ACTIVE (gph1-0) = 1, AP2CP_DUMP_NOTI (gph0-3) = 0.
3. Zero `ap2cp_msg` (IPC+G#800) and `cp2ap_msg` (IPC+G#804).
4. `gpio_power_off_cp` (lines 906-918): WAKEUP=1 (10 ms), WAKEUP=0, NRESET=0, CP_WRST_N=0, CP_PWR=0 (30 ms), PM_WRST_N=0 (50 ms).
5. `gpio_power_offon_cp` (lines 921-934): PM_WRST_N=1 (10 ms), CP_PWR=1 (10 ms), NRESET=1 (10 ms), CP_WRST_N=1.

`IOCTL_POWER_RESET`(normal) instead runs `power_reset_cp` (modem_ctrl_s5100.c:1152-1181), which drops the PCIe link and runs only steps 4-5.
After step 5 the CP boot ROM runs and waits to be found on PCIe; the AP does nothing else until `IOCTL_START_CP_BOOTLOADER`.

## 2. PCIe ch0 link bring-up for the modem

Driver: `samsung,exynos-pcie-rc` (soc-gs-6.1/drivers/pci/controller/dwc/pcie-exynos-rc.c), DesignWare core, ip-ver G#98_6500, 2 lanes, max Gen3 (zuma-pcie.dtsi:12-58; board overrides zuma-board-pcie.dtsi:10-22 set `use-cache-coherency`, `use-msi`, `use-sysmmu`, `use-l1ss`, `perst-delay-us` = 18000, `ep-device-type` = EP_SAMSUNG_MODEM; shusky sets `support-msi64-addressing`).
`pcie-clk-num` and `phy-clk-num` are 0 and the node has no power domain, so Linux enables no clock or power domain for it: HSI1 runs on whatever the bootloader left (to be confirmed by an oracle dump of CMU_HSI1).
There is no PHY firmware: the PHY is a fixed MMIO register table.

The modem driver calls `s5100_poweron_pcie` (modem_ctrl_s5100.c:1758-1874), which sets the RC's MSI target to `cp_msi_rmem` G#F620_0000 (line 1816) and calls `exynos_pcie_poweron(0, spd, width)` with Gen1 x1 for the ROM stage and Gen3 x2 afterwards (line 1817).
`exynos_pcie_rc_poweron` (pcie-exynos-rc.c:3792-3960) in state LINK_DOWN:
1. Enable the HSI1 PCIe SysMMU with identity maps of every CP shmem region (`cpif_pcie_iommu_enable_regions`, link_device_pcie_iommu.c:16-51; iova == pa).
2. Select pinctrl "active" (PERST gph0-0, CLKREQ gph0-1), write SOC+G#4000 = G#15 (line 3862), run `phy_all_pwrdn_clear` (ch0 branch of pcie-exynos-zuma-rc-cal.c:154-224).
3. `exynos_pcie_rc_establish_link` (lines 3536-3790), below.
4. First time only: rescan bus, program MSI (`exynos_pcie_rc_msi_init`, lines 3367-3460): DBI G#820/G#824 = G#F620_0000, ELBI G#18 MSI edge select, DBI G#828 (MSI_INTR0_ENABLE) = G#F1, unmask in DBI G#82C.
5. PCS+G#150 = G#3_00D5 (PLL and bias always on, line 3943).

`exynos_pcie_rc_establish_link`, per attempt (up to 10):
1. PHY config, ch0 branch of `exynos_pcie_rc_pcie_phy_config` (pcie-exynos-zuma-rc-cal.c:533-714): PHY+G#32C = 3; UDBG G#C710 bit1 = 0 and G#C700 bit1 = 0 (external PLL init); poll UDBG G#C704 bit3 (ext PLL lock); SOC G#4004 bit2 = 0, bits[5:4] = 3; ELBI G#80 = 4 (RC); ELBI G#3A4 = F, D, F (soft power reset); PMA reset ELBI G#1404/G#1408/G#1400 pulse; a fixed table of PMA writes and the PCS table (PCS G#190, G#154, G#100-G#17C); release PMA reset; poll PHY G#A80 bit0 (PLL), G#15C0 bit4 (CDR), G#140C bit7 (offset cal), each up to 10000 x 10 us; UDBG G#C710 bits[9:8] = 3; PHY+G#32C = 0; ELBI G#1078 = 1.
2. PMU RMW: address G#1546_3EC4, mask G#400, value G#400, done by SMC (see section 4 table) (line 3552).
3. UDBG G#C800 bits[6:5] = 0; PHY G#32C = 0; DBI G#890 = G#1_2000 (equalisation off).
4. PERST# (gph0-0) = 1, then sleep `perst-delay-us` = 18 ms (lines 3569-3575).
5. ELBI G#3BC |= G#11, ELBI G#3A0 = 2, ELBI G#74 = 1 (xfer pending), clear ELBI G#3A8 bits[11:0] (Q-channel gating off), ELBI G#474 = 1, ELBI G#1078 = 1.
6. `dw_pcie_setup_rc` plus `exynos_pcie_setup_rc` (lines 3145-3215): DBI G#8BC = 1 (RO write enable), DBI shadow G#10_0010 and G#10_0030 = 0 (no RC BAR/ROM), vendor/device ID, LNKCAP L1 exit + 8 GT/s, DBI G#B40 = 26 MHz aux clock, L1SS timing at G#B44, PM_CTRL = 0, LNKCTL2 target speed, DEVCTL2 completion timeout 44 ms.
7. IOCC (`exynos_pcie_rc_set_iocc`, lines 1974-2028): DBI G#8E8 = G#1010_1010 and SYSREG G#1202_0704 bits[1:0] = 3.
8. Lane width in PORT_LINK_CONTROL and LINK_WIDTH_SPEED_CONTROL, then ELBI G#54 = 1 (LTSSM enable, line 3654).
9. Poll ELBI G#2C8 bits[5:0] for G#11 (L0) every ~10 us, max 4800 polls (~48 ms); on timeout PERST# = 0, ELBI G#54 = 0, retry.
10. If target > Gen1 wait 3 ms and require negotiated speed >= target; clear ELBI G#0/G#4/G#8 IRQ status; enable IRQs.
11. iATU: region 0 (DBI G#30_0000..) CFG0 from CPU G#40FF_E000 to bus 1 dev 0 fn 0; region 1 (DBI G#30_0200..) MEM from CPU G#4000_0000 (limit +2 MiB) to bus G#14E0_0000 (lines 1644-1681, 3782-3784); ELBI G#74 = 0.

EP side (`s51xx_pcie_probe`, s51xx_pcie.c:366-461): write EP BAR0 = G#14E6_0000, read it back, `dbaddr_offset` = G#14E6_0000 minus the readback, enable memory + bus master.
The doorbell is a 32-bit MMIO write to (root-port memory window start + `dbaddr_offset`) (lines 419-426), which with the DT window should be CPU G#4006_0000 = bus G#14E6_0000; confirm on the Linux oracle from the `db_addr : ... val : ... offset` and `doorbell_addr ... (start ... offset ...)` log lines.
On every later power-on `s51xx_pcie_restore_state` rewrites BAR0 to that value if the EP lost it (lines 264-273).
The MSI address range G#F620_0000 is captured by the DWC as MSIs; offsets G#10-G#1F of the same page are ordinary DRAM the CP writes over PCIe.

## 3. Boot download protocol

IPC region layout (base G#EA40_0000; offsets from DT, kdev-zuma/dts/zuma-cp-s5300-sit.dtsi:69-102 and link_device_memory_legacy.c:90-201):

| Offset | Content |
|---|---|
| G#0 | magic: AP writes G#BDBD (`SHM_BOOT_MAGIC`) before boot and reads it back |
| G#4 | mem_access |
| G#8 / G#C / G#10 / G#14 | FMT txq head / tail, rxq head / tail |
| G#18 / G#1C / G#20 / G#24 | RAW txq head / tail, rxq head / tail |
| G#64 | AP writes `srinfo_offset` = G#40_0000 here |
| G#70 | AP writes `capability_offset` = G#A0 here |
| G#A0 | AP/CP capability words (both 0 on husky) |
| G#800 / G#804 | `ap2cp_msg` / `cp2ap_msg` |
| G#808 / G#80C | `ap2cp_united_status` / `cp2ap_united_status` |
| G#824 / G#82C | ap2cp kernel time / handover block info |
| G#1000 | FMT tx (G#1000) then FMT rx (G#1000) |
| G#3000 | RAW tx ring, G#1F_D000 bytes (boot channel AP->CP) |
| G#1_0000 | ROM boot image (inside the RAW tx ring, used before the ring is) |
| G#20_0000 | RAW rx ring, G#20_0000 bytes (boot channel CP->AP) |
| G#40_0000 | SR info, G#30_0000 bytes |

MSI page registers (`struct msi_reg_type`, modem_ctrl.h:13-22) at G#F620_0000: +0 msi_data, +4 msi_check, +8 err_report, +C reserved, +10 boot_stage, +14 img_addr_lo, +18 img_addr_hi, +1C img_size.
`boot_stage` bits (modem_ctrl.h:24-43): 0 ROM, 1 PCI linkup start, 2 PHY init done, 3 DBI done, 4 LTSSM disable, 5 LTSSM enable, 6 MSI start, 7 wait doorbell, 8 download PBL, 9 PBL done, 10 security start, 11 check BL1 ID, 12 jump BL1, 13 done; success = G#3FFF.

Doorbell values are `int_ap2cp_* | G#1_0000` (modem_ctrl_s5100.c:735-747): message G#1_0000, PCIe link ack G#1_000E.
AP->CP commands go into `ap2cp_msg` as `cmd | G#C0`, then the message doorbell (link_device.c:2686-2719, link_device_memory.h:58-87,436-468): INIT_START G#C1, INIT_END G#C2, PHONE_START G#C8, CRASH_EXIT G#C9, PIF_INIT_DONE G#CD.
CP->AP uses MSI vector 0 (`cp2ap_msg` handler) and vector 1 (`cp2ap_united_status` handler) of 4 allocated (modem_ctrl_s5100.c:750-776); the command is read from IPC+G#804.

Sequence as driven by the vendor daemon `cbd` (closed source; it owns the image list and the boot-channel payload):
1. `IOCTL_POWER_ON` or `IOCTL_POWER_RESET`(normal): section 1 (which one `cbd` uses is not visible).
2. `IOCTL_LOAD_CP_IMAGE` (`link_load_cp_image`, link_device.c:2042-2120): copies the first image into IPC + round_up(G#3000, 64 KiB) = G#1_0000, i.e. DRAM G#EA41_0000, at most G#7F_0000 bytes, and records its size.
3. `IOCTL_START_CP_BOOTLOADER`(normal) runs `start_normal_boot` (modem_ctrl_s5100.c:1335-1412):
   a. `init_control_messages` (lines 642-679): write G#40_0000 to IPC+G#64 and G#A0 to IPC+G#70, zero both united-status words and the capability words, put DS-detect in `ap2cp_united_status` bits[15:14].
   b. AP2CP_AP_ACTIVE = 1; write and verify magic G#BDBD at IPC+G#0 (`link_start_normal_boot`, link_device.c:2551-2580).
   c. `register_pcie` (lines 806-900): identity-map shmem in the PCIe SysMMU, sleep 200 ms, PCIe on at Gen1 x1 (section 2), EP probe, request MSIs.
   d. `set_cp_rom_boot_img` (lines 1274-1305): G#F620_0014 = G#EA41_0000, G#F620_0018 = 0, G#F620_001C = image size, then doorbell G#1_0000.
   e. Poll G#F620_0010 for G#3FFF every 20 ms, 200 tries (`check_cp_status`, lines 1232-1272): the CP ROM pulls the image from AP DRAM over PCIe and jumps to it.
   f. PCIe off (`s5100_poweroff_pcie`, lines 1647-1756): wait 30 ms, AP2CP_WAKEUP = 0 (5 ms), RC poweroff (PME turn-off, PERST# low, LTSSM off, PHY power-down).
   g. Poll CP2AP_WAKEUP (gpa6-5) for 1, every 20 ms, 200 tries.
   h. PCIe on at Gen3 x2: AP2CP_WAKEUP = 1 (5 ms), RC poweron, restore EP config/BAR0, doorbell G#1_000E (link ack).
4. `cbd` then writes the remaining images to `/dev/umts_boot0` (channel 241, G#F1): each `write()` becomes frames with a 12-byte SIT header {u16 G#ABCD, u16 frame seq, u16 cfg = G#C000, u16 len incl. header, u8 ch = G#F1, u8 ch seq, bytes 10-11 unused} placed in the RAW tx ring with no doorbell; CP replies arrive in the RAW rx ring and are polled (bootdump_io_device.c:454-600, link_device.c:1416-1426,1901-1940, link_device_memory_legacy.c:271-330, modem_io_device.c:554-598, include/exynos_ipc.h:13-50).
   The file names, their order and the request/response format on channel 241 are not in any GPL source; they come from `cbd` and the CP bootloader.
5. The main CP firmware raises CP->AP INIT_START; the AP initialises pktproc (DL/UL rings in G#E800_0000) and answers PIF_INIT_DONE (link_device.c:457-520).
6. CP raises PHONE_START; the AP checks capabilities, re-inits the legacy link and answers INIT_END (if RIL has the channels open), then completes `init_cmpl` (link_device.c:526-640).
7. `IOCTL_COMPLETE_NORMAL_BOOTUP` (`complete_normal_boot`, modem_ctrl_s5100.c:1414-1481) waits up to 15 s for step 6, enables L1.2, arms the PHONE_ACTIVE (gpa7-0) and CP2AP_WAKEUP (gpa6-5) interrupts and marks the modem ONLINE.

Image source: the `modem` partition (A/B, ext4, by-name `modem`, mounted read-only at `/mnt/vendor/modem_img`; device/google/zuma conf/fstab.modem).
Exact file names inside it are not in the public sources; list the partition (readable cold via ferros UFS) or capture `cbd` from the Linux oracle.

## 4. Signing and verification

On this PCIe path the AP verifies nothing and makes no SMC for the modem images: `security_req` (`IOCTL_REQ_SECURITY`, SMC G#8200_0700 family) is wired only for `LINKDEV_SHMEM` (link_device.c:3720-3726, 2253-2350), and `CP_SECURE_BOOT` is off in the shusky defconfig.
The CP ROM reports a security step itself in `boot_stage` bits 10-12 (security start, check BL1 ID, jump BL1), so the first image is checked inside the CP before it runs.
Whether later images are checked by the CP bootloader is not visible from the AP side.

## 5. Minimal bare-metal sequence

| # | Step | Mechanism | EL3? |
|---|---|---|---|
| 1 | Keep DRAM G#EA40_0000+G#C0_0000, G#F620_0000+G#1000, G#E800_0000+G#200_0000 out of ferros' allocator; map IPC uncached or do cache maintenance | ferros memory map | no |
| 2 | Program the 11 CP pads and PERST/CLKREQ as in section 1 table, AP2CP outputs low | GPIO_HSI1 G#1204_0000, GPIO_ALIVE G#154D_0000 | no, but confirm GPIO_ALIVE writes stick from EL2 |
| 3 | Zero boot_stage, set AP_ACTIVE/DUMP_NOTI, run the off-then-on GPIO sequence with its delays | GPIO DAT writes | no |
| 4 | Load the first CP image at G#EA41_0000; write G#BDBD at G#EA40_0000; write the control-message fields | DRAM | no |
| 5 | PCIe ch0 PHY config, PERST# high, 18 ms, RC setup, LTSSM, L0 at Gen1 x1, iATU, MSI target G#F620_0000 | PCIe MMIO | no |
| 5a | PMU G#1546_3EC4 RMW mask G#400 value G#400 | SMC G#8200_0504 (x1 = addr, x2 = 2 (RMW), x3 = mask, x4 = value), `rmw_priv_reg` in soc-gs drivers/soc/google/exynos-pd_el3.c | yes on Linux: EL3 "priv reg" service; ferros at EL2 can issue the same SMC, or test a direct write |
| 6 | SysMMU HSI1 (G#1206_0000) and S2MPU HSI1 (G#1209_0000): either bypass or identity-map the CP regions | MMIO | no, but S2MPU state is set by the bootloader and normally owned by pKVM; check it does not block the CP's DMA |
| 7 | Enumerate the EP, BAR0 = G#14E6_0000, memory + bus master on | config space via CPU G#40FF_E000 | no |
| 8 | Write G#F620_0014/18/1C, doorbell G#1_0000, poll G#F620_0010 for G#3FFF | DRAM + doorbell MMIO | no |
| 9 | Drop the link, wait CP2AP_WAKEUP high, bring the link up at Gen3 x2, rewrite BAR0, doorbell G#1_000E | as step 5/7 | no |
| 10 | Feed the remaining images over the RAW ring on channel G#F1 using the `cbd` protocol | DRAM rings | no, but protocol unknown |
| 11 | Answer INIT_START with PIF_INIT_DONE and PHONE_START with INIT_END; watch PHONE_ACTIVE | DRAM + doorbell + MSI | no |

The only EL3-mediated access in the whole Linux path is the PMU write in step 5a; nothing EL3-only is required for image verification.
The open items are the step-10 protocol, the HSI1 clock/S2MPU state left by the bootloader, the exact doorbell CPU address, and the image file names.
Oracle captures that close them: the MMIO trace of the ch0 PCIe and PMU G#1546_3EC4 accesses during Linux modem boot, the IPC RAW rings (G#EA40_3000 and G#EA60_0000) while `cbd` runs, and a listing of the `modem` partition.

## Source lines used

- radio-s5300/modem_ctrl_s5100.c: 104-120, 642-679, 733-804, 806-900, 906-934, 968-1037, 1059-1097, 1152-1181, 1232-1305, 1335-1481, 1647-1874, 2048-2125.
- radio-s5300/modem_ctrl.h: 10-43; modem_prj.h: 56-132; modem_utils.c: 612-641.
- radio-s5300/link_device.c: 457-520, 526-640, 1416-1426, 1901-1940, 2013-2120, 2253-2350, 2551-2580, 2686-2724, 3602-3650, 3700-3736, 3891-3940, 4195-4260.
- radio-s5300/link_device_memory.h: 58-87, 195-196, 405-410, 436-468, 600-623; link_device_memory_legacy.c: 90-201, 271-330; link_device_pcie_iommu.c: 16-51.
- radio-s5300/s51xx_pcie.c: 60-140, 240-280, 366-461; bootdump_io_device.c: 138-300, 454-600; modem_io_device.c: 554-598; include/exynos_ipc.h: 13-50; Kbuild; Kconfig: 20-161.
- soc-gs-6.1/drivers/pci/controller/dwc/pcie-exynos-rc.c: 393-428, 1471-1507, 1644-1681, 1974-2028, 2083-2085, 2262-2271, 2295-2307, 3056-3071, 3145-3215, 3367-3460, 3536-3790, 3792-3960, 3962-4065, 4606-4623, 5429-5438, 5728.
- soc-gs-6.1/drivers/pci/controller/dwc/pcie-exynos-zuma-rc-cal.c: 154-224, 244-274, 276-715; pcie-exynos-rc.h: 19-313; pcie-exynos-common.h: 20, 52-53, 89-92.
- soc-gs-6.1/drivers/iommu/exynos-pcie-iommu-zuma.c: 204-230; soc-gs (6.1 branch) drivers/soc/google/exynos-pd_el3.c: set/get/rmw_priv_reg; include/linux/soc/samsung/exynos-smc.h: 45; include/dt-bindings/soc/google/exynos-cpif.h: 84-95, 136-145, 319-322.
- soc-gs drivers/pinctrl/gs/pinctrl-gs.c: 59-60, 216-224, 274-277 (identical on the 6.1 branch).
- kdev-zuma/dts: zuma-cp-s5300-sit.dtsi 25-102, 478-540; zuma-board-cp-s5300-sit.dtsi 16-154; zuma-rmem.dtsi 109-131; zuma-pcie.dtsi 12-72; zuma-board-pcie.dtsi 10-29; zuma-s2mpu.dtsi 85-90; zuma.dtsi 464; zuma-board.dtsi 10-12.
- kdev-shusky: shusky_defconfig 1-13; dts/zuma-shusky-pcie.dtsi 9-11; dts/zuma-shusky-cp-features.dtsi 10-12; dts/zuma-husky-common.dtsi 8-24.
- device/google/zuma (gitiles, main): conf/fstab.modem.

## Boot channel G#F1: captured (2026-10-19)

Captured on Android under the hv with only the IPC control page G#EA40_0000 trapped (`FERROS_HV_MODEM_RING=1 FERROS_HV_ORACLE_STEP=1`, see below), decoded with `cargo run -p oracle-decode -- modem-ring < trace` (tools/oracle-decode); the modem still came up ONLINE under the trap.
The raw trace stays local (`/mnt/Harbor/tmp/modem-capture`): the NV images it carries are per-unit.

Every frame is a 12-byte SIT header {G#ABCD, u16 frame seq, u16 cfg (G#C000 AP->CP, 0 CP->AP), u16 length incl. header, u8 channel G#F1, u8 channel seq, 2 spare}, then a payload whose first u16 is the command.
AP commands are G#Axxx and the CP answers each with the same number in G#Cxxx; a data frame is {u16 G#AnnB, u16 chunk length + 8, u32 section size, u32 offset, data}, at most G#C000 data bytes, and each one is acked with G#CnnB before the next.
The data is the raw section bytes, unmodified (first chunks match `modem.bin` at the TOC offsets).

The whole conversation, in order (the ROM stage before it is the BOOT section at G#EA41_0000 + doorbell, section 3):

| AP | CP | Meaning |
|---|---|---|
| G#A110 | G#C110 | hello |
| | G#C11B | CP bootloader ready |
| G#A11D | G#C11D | |
| G#A120 / data G#A12B x1998 / G#A321 {u16 0, u32 CRC} / G#A12D | G#C120 / G#C12B each / G#C320 / G#C12D | MAIN, G#5DA_0C00 bytes; G#A321 carries MAIN's CRC from the TOC (G#BEB4_3318) |
| G#A130 / G#A13B x96 / G#A13D | acks | VSS, G#47_CC0C bytes |
| G#A140 / G#A14B x1 / G#A14D | acks | APM, G#B498 bytes |
| G#A150 / G#A15B x11 / G#A15D | acks | NV_NORM, G#8_0000 bytes = `/mnt/vendor/efs/nv_normal.bin` |
| G#A160 / G#A16B x11 / G#A16D | acks | NV_PROT, G#8_0000 bytes = `/mnt/vendor/efs/nv_protected.bin` |
| G#A170 / G#A17B x11 / G#A17D | acks | REPLAY, G#8_0000 bytes = `/mnt/vendor/modem_userdata/replay_region.bin` |
| G#A400 | G#C400 | start: the rings reset and the main firmware runs |

Section n's begin/data/end are G#A1n0 / G#A1nB / G#A1nD with n = the TOC entry id.
`modem.bin` (in the `modem` partition, `images/default/`) starts with a TOC of 32-byte entries {name[12], u32 file offset, u32 CP load address, u32 size, u32 CRC, u32 id}:

| Name | File offset | Load | Size | CRC | Id |
|---|---|---|---|---|---|
| BOOT | G#410 | 0 | G#1_6800 | G#3842_82CC | 1 |
| MAIN | G#1_6C10 | G#4001_0000 | G#5DA_0C00 | G#BEB4_3318 | 2 |
| VSS | G#5DB_7810 | G#4F90_0000 | G#47_CC0C | G#CDB6_2B7F | 3 |
| APM | G#623_441C | G#202_E000 | G#B498 | G#9413_0678 | 4 |
| NV_NORM | not in file | G#4D60_0000 | G#8_0000 | | 5 |
| NV_PROT | not in file | G#4D68_0000 | G#8_0000 | | 6 |
| REPLAY | not in file | G#5A40_0000 | G#8_0000 | | 6 (sent as section 7) |
| INFO | G#623_F8B4 | G#4000_9000 | G#D0 | G#FDA3_B5AD | 0 (not sent) |

After G#C400 the CP opens channel G#29 (41), a remote-file service: it asks for paths such as `/vendor/firmware/carrierconfig/manifests/...` and the AP streams the files back (Android's `rfsd`).
A cold ferros modem boot therefore needs, besides section 1-2: `modem.bin` (or its sections), the three per-unit NV files, and later a channel-41 file server.

### Capture method

`FERROS_HV_MODEM_RING=1` makes the hv log each frame the AP puts in the RAW TX ring (bracketed by its write of the TX head, IPC+G#18) and the CP frames it consumes from the RAW RX ring (bracketed by its write of the RX tail, IPC+G#24).
`FERROS_HV_ORACLE_STEP=1` keeps a trapped page trapped through accesses without a syndrome (the driver's memcpy into IPC+G#82C returned the page to the guest on the first try): the hv remaps the page, single-steps the guest over that one instruction with debug exceptions routed to EL2 and interrupts masked, and unmaps the page again at the step exception.

```bash
FERROS_HV_NO_PMU_READ=1 FERROS_HV_STAGE2=1 FERROS_HV_ORACLE=1 FERROS_HV_MODEM_RING=1 FERROS_HV_ORACLE_STEP=1 FERROS_HV_ORACLE_CAP=6000 FERROS_HV_ORACLE_PAGES="G#EA40_0000" FERROS_HV_ORACLE_QUIET="G#EA40_0018,G#EA40_001C,G#EA40_0020,G#EA40_0024" HV_CMDLINE="loglevel=4" tools/husky-hv.sh --flash
```

## ferros cold bring-up: `diag modem sN` (written 2026-10-19 night, not yet run)

`kernel/src/modem.rs` runs stages 0..=N, each repeating the ones before it so a hang points at the stage that caused it (the payloads/pcie1 pattern, ported to ch0):

| Stage | What | Pass looks like |
|---|---|---|
| s0 | read only: pd_hsi1 status (EL3 read), CMU_HSI1 gates on the ch0 path, PMU G#3EC4, GPIO, S2MPU/SysMMU HSI1, ELBI LTSSM, DBI id, boot_stage | HSI1 powered, every gate open |
| s1 | power_on_cp by GPIO with Linux's delays, then a second of CP2AP pin changes | PS_HOLD rises (the CP is running its ROM) |
| s2 | PERST low, CLKREQ, PMU isolation release, SOC+G#4000, ch0 power-down clear, ch0 PHY table, PLL/CDR/offset-cal polls | the three locks |
| s3 | PMU bit 10, UDBG G#C800, RC setup (Gen1 x1), IOCC, PERST high + 18 ms, LTSSM | L0 (G#11) |
| s4 | iATU (CFG0, MEM G#4000_0000 -> bus G#14E0_0000), CP config space, BAR0, doorbell address from its readback, bridge window, memory + bus master, MSI to G#F620_0000 | vendor G#144D (Linux reads device G#A5A5), doorbell G#4006_0000 |
| s5 | HSI1 S2MPU protection off, BOOT section from `modem_a` into G#EA41_0000, control words, magic G#BDBD, image address/size in the MSI page, doorbell G#1_0000, poll boot_stage | G#3FFF |

After s5, the next steps are the link cycle (drop the link, wait for CP2AP_WAKEUP, Gen3 x2, doorbell G#1_000E) and the channel-G#F1 download in the captured order.
`diag modem files` and `diag modem readmain` check the flash path first (expected MAIN BLAKE3 prefix 14df88e07f8aad008ab8fff8a4256d12).

## Stages 6-7: the link cycle works, the boot channel answers once (2026-10-20)

**Stage 6, the link cycle, works.** After the ROM stage the CP jumps to the BOOT image it pulled and re-initialises its endpoint, so the link must be dropped and retrained. Two steps of `exynos_pcie_rc_poweroff` (pcie-exynos-rc.c 4005-4050) are easy to miss and the retrain fails without either: the PHY input clock goes back to the oscillator (`SOC + G#4000 &= ~3`) and a SOFT_PWR_RESET pulse runs (ELBI G#3A4 bit 1 cleared, 20 us, set) before `phy_all_pwrdn`. With them:

```
cycle: link dropped, waiting for the CP
cycle: CP2AP_WAKEUP high after A#156 ms
link up on attempt A#1 (Gen3 x2); status G#3021_0000   (DL Link Active, 2 lanes)
link ack rung (G#1_000E)
```

Asking for Gen1 x1 on the second link never trains (eight attempts bounce POLL_ACTIVE <-> POLL_CONFIG); Gen3 x2 trains first try and negotiates down to 2.5 GT/s x2. `s5100_poweroff_pcie` refuses to drop the link when CP2AP_WAKEUP already reads 1 (`modem_ctrl_s5100.c:1661-1675`), and after the ROM stage it reads 0 for the first ~150 ms and 1 afterwards — so whether Linux cycles the link depends on when it looks.

**Stage 7, the boot channel, answers the first frame and then nothing.** The rings have to be initialised exactly as `init_legacy_link` does (link_device_memory_legacy.c:228) or the first frame has nowhere to go: magic (IPC+0) and mem_access (IPC+4) to zero, all four cursors of both ring pairs (IPC+G#8..G#24) to zero, then magic G#BDBD and mem_access 1, both read back. On a cold boot those cursors hold G#FFFF_FFFF.

With that, `A110` is answered with `C110` — the boot channel is alive both ways. Every frame after it is **consumed** (the CP advances the tx tail to the head within ~500 us) and **never answered**, whatever it is: `A11D`, `A120`, a data frame. The rx head stays at G#10.

Ruled out:
- The per-frame signal. In the whole Android capture the AP writes `ap2cp_msg` exactly once (zero, at `init_legacy_link`) and never again, and rings no doorbell per boot-channel frame: the CP polls the ring. Writing G#81 + doorbell per frame and not writing it behave identically — the first frame is answered either way.
- The FMT ring: empty throughout (head 0, tail 0), so no reply is hiding there.
- The root complex's MSI status left set (DBI G#830, write-1-to-clear): clearing it after each reply changes nothing.
- The CP's unprompted `C11B` being a required gate: it never comes here, and skipping it does not unblock the next frame.

G#A110 / G#A11B / G#A11D are section 1 (BOOT, TOC id 1) begin / data / end on this channel, not a handshake — the per-section pattern is G#A1n0 / G#A1nB / G#A1nD with n the TOC id, so the opening pair is BOOT's, which the ROM already has.

**That capture was taken (cursors not quiet) and explains the gap: the CP moves the AP's tx cursors itself.** Between `C110` and `C11B`, with no write from the AP, both the tx head and the tx tail go from G#10 to G#438 — the CP repositions the ring from its side, and only then does the AP write `A11D` at G#438. The AP therefore has to re-read the head before every frame (ferros does) and, more importantly, **wait for `C11B` before sending the next frame**, because that is when the cursors move.

The capture also corrects one control-message field: Linux writes `ap2cp_united_status` (IPC+G#808) as **zero**, not with a DS-detect value in bits [15:14]. ferros matches it now; it made no difference to the stall.

So the single open question is narrow: **what makes the CP emit `C11B` and reposition the cursors.** It happens ~30 ms after `C110` under Linux and never here, and pushing on without it writes the next frame at an offset the CP has not moved to, which is why everything after is consumed in silence. Everything else about the channel is understood and matches.

## 2026-10-24 night: the boot channel runs through — MAIN, VSS and APM loaded

The stall was ours. Decoded from cbd (its own symbol table rides in `.gnu_debugdata`: `build_std_dload_control`, `std_boot_load_cp_images`, `std_udl_req_resp`, `std_dl_tx_frame_sit`) and re-read off the captures: **stage 1 is the TOC itself** — G#A110 → G#C110, one data frame **G#A11B carrying modem.bin[0..G#410]** (the table of contents and its signature blob) → its ack G#C11B, then G#A11D → G#C11D. The "unprompted C11B" was that ack: the hv capture had missed the one A11B frame (one gap in 2498 TX frames, exactly G#428 bytes: header + {A11B, len, total, offset} + G#410), ferros never sent it, and the CP waited for it and dropped everything after. Corrections to the notes above: A110/A11B/A11D are the TOC stage, not BOOT; C11B is an ack; the CP never moves the AP's cursors; n in A1nX is the stage number (TOC index), not the TOC id (they agree up to APM; REPLAY is stage 7).

Also fixed: the frame counter is a u16 in header bytes 2–3 (the channel's own sequence its low byte); every frame occupies a multiple of 8 bytes in the ring (zero filled, both directions); the CRC request G#A3n1 is answered G#C3n0 (G#C320 for MAIN). And the endpoint's config space reads all ones for up to ~1 ms after the link trains: `endpoint` now waits for it.

Measured: TOC acked; MAIN G#5DA0C00 bytes in 1998 frames, 12.6 s, its CRC accepted (G#C320); VSS G#47CC0C in 96 frames; APM G#B498 in 1. `diag modem s7` stops there on purpose: the three NV stages (calibration, the IMEIs) are per-unit files on f2fs, and G#A400 starts the CP's main firmware, which without its own NV would come up on the air with no identity. cbd stands in all-G#FF NV when a file is missing; ferros does not, until the real NV (or an owner decision) is in hand.

**The NV files are readable (2026-10-25):** `ferros_f2fs` (read-only f2fs: the newer valid checkpoint pack, the NAT through the checkpoint's journal, compacted or normal summaries, inline data and dentries, direct/indirect node trees) reads `efs/nv_normal.bin`, `efs/nv_protected.bin` and `modem_userdata/replay_region.bin` (each G#8_0000 bytes) from the device's flash in 20 ms (`diag modem files` prints sizes and a short BLAKE3 of each, never contents). Checked twice: on host images of both partitions against `dump.f2fs` and against Android's own `cat` of the files, and on the device, where ferros's reads hash the same as Android's (taken with no boot of Android between). The modem rewrites the efs files while Android runs (the hashes move between Android sessions); `replay_region.bin` moves inode as it is replaced. The `.md5` files beside the NV files hold 32 hex digits that are not the plain MD5 of the file (salted or over something else; not needed). **The whole download runs (2026-10-25 night, `diag modem s7`):** TOC, MAIN (1998 frames, 12.6 s, CRC accepted G#C320), VSS (96), APM (1), then NV_NORM, NV_PROT and REPLAY as sections 5, 6, 7 (11 frames each, 56 ms each) straight from the f2fs files, every frame acked; the CP's message word reads G#83 and boot_stage G#3FFF after. ferros stops there: **G#A400 START waits for the owner's go-ahead**, since it puts this device on the air under its own identity, and after it the CP opens channel G#29 (the remote-file service) that ferros does not serve yet. `diag modem off` powers the CP down again.

## 2026-10-28 night: START, and the main firmware's first word

`diag modem s8` = stage 7, then START (G#A400; the owner cleared START and data bring-up on 2026-10-26, nothing voice, SMS, MMS or emergency), then ten seconds of watching, answering nothing.
- **START is acked:** G#C400.
- **INIT_START:** 373 ms later `cp2ap_msg` goes from G#83 to G#C1, which is INIT_START (`cmd | G#C0`, link_device_memory.h). `cp2ap_status` stays 0, `boot_stage` G#3FFF, PHONE_ACTIVE and CP2AP_WAKEUP both 1.
- **Then nothing more in ten seconds:** no frame on the RAW or FMT rings, no further message. That is as the driver has it: the main firmware waits for the AP's answer to INIT_START, PIF_INIT_DONE (G#CD), which the AP sends only after initialising pktproc, the DL/UL packet rings in G#E800_0000 (link_device.c 457-520).
- **Afterwards:** `diag modem off` powers the CP down.

**Next:** pktproc's ring layout and init from the GPL cpif source, then PIF_INIT_DONE. Then PHONE_START → INIT_END (link_device.c 526-640), then the channel-41 remote-file service.

### What the AP owes the CP after INIT_START (read from the GPL source, 2026-10-28)

**Sources:** the zuma driver is `radio-s5300/` in the reference tree (built as `s5300:cpif`, kdev-shusky/BUILD.bazel:104), not the older soc-gs cpif. The DT is `kdev-zuma/dts/zuma-cp-s5300-sit.dtsi`. Line references below are into those two. Spot-checked: the INIT_START handler, the capability bits, the DT's pktproc values.

**INIT_START (G#C1) → PIF_INIT_DONE (G#CD), `cmd_init_start_handler` (link_device.c 457-522):**
1. `pktproc_init`: the four DL queues. Per queue: descriptors cleared, `fore_ptr = rear_ptr = 0`; `cp_desc_pbase`, `cp_buff_pbase` and `num_desc` written into the queue's info entry (32-bit addresses, `pktproc_use_36bit_addr` 0); empty buffers pre-posted, `fore_ptr` advanced. No doorbell.
2. Capabilities: `ap_cap[0]` = G#3 (bit 0 PKTPROC_UL, bit 1 CH_EXTENSION) at IPC+G#A0, `ap_cap[1]` = 0 at IPC+G#A8. The CP's own are at IPC+G#A4 and +G#AC. Already done once at probe: IPC+G#70 = G#A0 (the capability pointer), IPC+G#64 = G#40_0000 (srinfo).
3. PIF_INIT_DONE: `ap2cp_msg` = G#CD, then the message doorbell (G#1_0000).

**The DL info header** at G#E800_0000 (`struct pktproc_info_v2`, little-endian, link_rx_pktproc.h 51-72):

| field | value / layout |
|---|---|
| word 0 | `num_queues`[3:0] 4, `desc_mode`[5:4] 1 (sktbuf), `irq_mode`[7:6], `max_packet_size`[23:8] 1584 |
| `q_info[i]`, i = 0..3, 20 bytes each from +4 | {`cp_desc_pbase`, `num_desc`, `cp_buff_pbase`, `fore_ptr`, `rear_ptr`} |

- **Layout:** info at +0 (G#1000), descriptors from +G#1000, buffers from +G#10_0000 (G#1B0_0000, G#6C_0000 a queue).
- **Addresses:** the CP sees the region at G#2000_0000 (`pktproc_cp_base`): AP physical = CP address − G#2000_0000 + G#E800_0000.
- **Sktbuf descriptor** (16 bytes): u64 {`cp_data_paddr`[35:0], `control` byte 5 (b7 HEAD on the first, b3 RINGEND on the last), `status` byte 6 (b0 DONE)}, u16 length @8, u16 filter @10, u16 info @12, u8 `channel_id` @14, u8 itg @15.
- **Who moves what:** the AP owns `fore_ptr` (it posts empty buffers), the CP owns `rear_ptr` (it advances past filled ones). A per-queue MSI tells the AP data is there.
- **Size estimate:** about 3456 descriptors a queue at a 2048-byte stride. This assumes Linux's skb padding: 1584 plus the skb overhead, rounded to a power of two. Not confirmed (kernel headers are not in the tree); on bare metal the stride is ours to choose.

**PHONE_START (G#C8) → INIT_END (G#C2) (link_device.c 526-647):**
1. **The capability check:** `(ap ^ cp) & ap` must be 0, so the CP must report at least G#3.
2. **`pktproc_init_ul`:** UL info at CP G#21C0_0000, two queues (q0 1024-byte, 1760 descriptors; q1 2048-byte, 880). The AP writes the queue entries and *reads* `end_bit_owner` and `cp_quota`, which the CP has filled.
3. **`init_legacy_link`:** IPC magic G#AA, mem_access 1, the FMT and RAW cursors zeroed.
4. **INIT_END:** G#C2.

**Channels:**
- **Data, pktproc only:** PS channels G#B5-G#D3 (181-211, `rmnet`). Raw IP, the channel in the descriptor.
- **Legacy RAW ring:** channel 41 (`umts_rfs0`, the remote-file service), as are DUN 21, DM 81 and loopback 82.
- **Legacy FMT ring:** FMT 245/246.

**Open:** how the CP maps its G#2000_0000 window onto G#E800_0000 (`use_dedicated_baaw` is 0 on husky, so probably fixed in the CP firmware); which MSI data value the CP uses per DL queue (the AP never tells it); whether the DL info header must be rewritten at INIT_START (Linux writes it once, at probe).

**Next on the bench:**
1. Write the DL info and descriptors.
2. Answer PIF_INIT_DONE, and watch for PHONE_START and the CP's capability words.
3. Answer INIT_END; the channel-41 requests then arrive on the RAW ring.

## 2026-10-29: ONLINE, and the handover block that makes the CP speak

**The handshake (`diag modem s9`, `sa`):** INIT_START (G#C1) 374 ms after START → PIF_INIT_DONE (G#CD), PHONE_START (G#C8) 6 ms later → INIT_END (G#C2); PHONE_ACTIVE stays high, no CRASH_EXIT. Corrections to the notes above:
- husky's DT claims no AP capabilities (`ap_capability_0/1 = 0`), so neither do we; the CP reports part 0 = G#7, part 1 = 0 (IPC+G#A4, +G#AC — the AP's words are +G#A0, +G#A8).
- With no `LINK_ATTR_SBD_IPC` the INIT_START handler is just `pktproc_init` and the capabilities. Stage `a` lays out the DL rings as Linux would (four queues of 3456 2 KiB buffers in place at G#E800_0000, the SysMMU in bypass so IOVA = physical) and runs `init_legacy_link` at PHONE_START; the CP does not need pktproc to come ONLINE.
- `ap2cp_united_status` is G#0 then G#4000 (dual-SIM detect = 1) in both captures; an earlier reading missed the second write.

**The CP stays silent after INIT_END until it has the handover block.** `struct t_handover_block_info` (G#A1 bytes at IPC+G#82C, `ap2cp_handover_block_info`) is the first thing cbd writes before every boot (the memcpy at the top of both captures), via `IOCTL_HANDOVER_BLOCK_INFO`. Decoded from cbd (`update_handover_block_info`, `scan_cdt_property_data`; the vendor image's `/bin/cbd` carries its symbols in `.gnu_debugdata`):

| offset | field | source on a normal boot of a user build |
|---|---|---|
| G#00 | version | 1 |
| G#04 | project_id | cdt[0] (platform) |
| G#08 | revision | `hwinfo` from `hardware_config.json` (absent on husky's radio build → 0) |
| G#0C, G#10 | major_id, minor_id | cdt[3], cdt[4] |
| G#14, G#18 | modem_sku, modem_hw | cdt[6], cdt[7] |
| G#1C | cpinfo0 | 0 (set for factory boot modes only) |
| G#20 | cpinfo1 | 0 (set after an EFS clear only) |
| G#24 | cpinfo2 | `/chosen/config/modem_flag` (absent on husky) |
| G#28 | rf_sub | cdt[8] |
| G#2C | rf_config | `rfid` from `hardware_config.json`, else `/chosen/plat/rfid` |
| G#30-G#38 | reserved | cdt[1], cdt[2], cdt[5] |
| G#3C | reserved | 0 (a userdebug build puts a marker here) |
| G#40, G#50 | cpid[2] | `/chosen/config/imei1`, `imei2`, 16 bytes each (per-unit: never printed or stored) |
| G#60 | cpsig | 64 bytes of `/mnt/vendor/persist/modem/cpsha` (persist is f2fs), then a NUL |

cdt[] is bootconfig `androidboot.cdt_hwid`, parsed by cbd as `0x%04x%02x%02x%04x%02x%02x%02x%02x%04x%08x`. ferros assembles the block in place at a real boot from ABL's tree (a reload has none; the IPC page keeps it) and adds cpsig at the ROM stage. A zeroed block changed nothing; the real one did.

**What the CP says, unanswered (90 s watch):** 1.2 s after INIT_END, two frames on the FMT ring, then nothing:
- ch 130 (`oem_ipc1`): a protobuf setting `persist.vendor.modem.experiment.volte_mif_off` to "1" — the CP pushing a property to the AP's property manager.
- ch 132 (`oem_ipc3`): a protobuf of six {index, ~40 000} entries and two 32-bit words, probably a memory-clock (MIF) request for the clock manager.

Both are served on Android by `/vendor/bin/shared_modem_platform` (Rust; opens `/dev/oem_ipc1` and `/dev/oem_ipc3`). No remote-file request, no RIL frame, no DL packet follows. In the Android capture the CP's first channel-41 frame carries link frame number G#34, so about 51 frames had already passed on FMT by then: the CP expects an FMT conversation (the platform services and the SIT RIL on channels 245/246) before it asks for files.

**Next:** the oem_ipc protocol from `shared_modem_platform`, then the RIL's opening messages from `libsitril.so` (vendor image, `/lib64`). Data only: nothing voice, SMS or emergency.

## 2026-10-29 evening: the data stack registers (LTE and NR) from a cold ferros

`diag modem s10` (and `s11`) now ends with the Verizon stack (stack 1, RIL channel 246) home on the network: about 1.2 s after SIT_SET_ALLOW_NETWORK the CP reports a physical-channel config and NITZ, its PS registration reads `01 00 00 14` (home, NR) at 15 s and `01 00 00 0E` (home, LTE) at 30 s. Nothing is replayed from Android; the sequence is ferros's own (radio on, the carrier-config manifest handshake, UICC subscription, a radio cycle, the six Verizon data profiles, the allowed networks).

**What held it back was the UE-capability file service, not any RIL message.** The CP reads its UE-capability files (`WILDCARD.binarypb`, then `VZW.binarypb`, from the modem image's `/images/default/uecap`) over the modem service on channel 130 (`UecapFileMessage`). Its read request names a block size (field 2: 4000 on this firmware), and it books one token per block it expects: its next request's token comes exactly ⌈size / 4000⌉ later (6 then 131 for the 496 290-byte WILDCARD file). Android's `shared_modem_platform` answers block k at offset 4000·k with the request's token + k. ferros had answered in 1 KiB blocks, all under the request's token. The CP took that without complaint and then never searched: both stacks stayed `00 00 00 0E` (not registered, not searching) through every RIL experiment.

How it was found: a kprobe trace of Android's boot in both directions (cpif `txq_write` and `pass_skb_to_demux`, the frames' first 512 / 256 bytes), then a replay of all 264 of Android's AP→CP requests on channels 129, 132, 245 and 246 at Android's own times after ONLINE, with ferros's own setup actions off. That replay still left the stack not searching, so the RIL side was cleared. The difference left was in what ferros answers, and the trace's channel-130 responses showed the block and token pattern.

A 4000-byte block does not fit one SIT frame, so the link layer now sends multi-frame packets as cpif does (`exynos_build_fr_config`, `modify_next_frame`). Each frame holds at most 2 KiB with its header. The first carries cfg `(G#80 | packet index) << 8 | frames after it`, with a 6-bit index per channel counting from 1. Each next frame carries the count less one, and the last swaps G#80 for G#40 with a count of 0. Android's trace shows `81 01`, then `41 00`, for a two-frame packet (cfg bytes high, low).

Checked and matching Android on the way, so not the cause:
- **Handover block:** identical. A kprobe at `update_handover_block_info` gave version 1, project 4, major 1, G#30/G#34 = 2/6, everything else zero in the board words; ferros builds the same from `androidboot.cdt_hwid`.
- **IMSI-encryption key:** SIT_SET_CARRIER_INFO_IMSI_ENCRYPTION fails with error 22 on Android as well.
- **Data profiles:** the two id −1 data profiles get error 2 on Android too.
- **PREFERRED_DATA_MODEM:** Android sends it on channel 245 (stack 0) with value 1, and never sends SET_PS_SERVICE.

**Next:** the data call (SIT_SETUP_DATA_CALL on the internet profile) and packets over pktproc DL/UL.

## 2026-10-29 night: the data call, and the first round trip over cellular

`diag modem s12` brings up the internet PDN and moves packets both ways. Once stack 1 is home, ferros sends one SIT_SETUP_DATA_CALL on VZWINTERNET, laid out as Android's RIL sends it; the full 983-byte request was captured with a second kprobe on `txq_write` covering bytes 512-1023.

| Offset | Field |
|---|---|
| G#C | call id (the AP numbers its calls from G#11; SIT_DEACT_DATA_CALL names the same id) |
| G#D | radio technology 14 |
| G#10 | APN |
| G#DA | PDP type 3 |
| G#F1 | APN types (u32) |
| G#F5 | 2 (u32) |
| G#FC, G#101 | -1 (s32 each) |
| G#105 | 1 |
| G#106 | 2 |
| G#10A | the APN again |

From about G#1F4 on, Android's RIL sends uninitialised stack bytes (kernel pointers, a log line); ferros sends zeros. The reply (304 bytes) carries the status (u16) at params G#0, then the call id, the active flag and the PDP type, then the IPv4 address, the 16-byte IPv6 address at params G#9, DNS, gateway, and the MTU (1428) at params G#FA. The CP answers about 5 s after the request: error 0, status 0, call id G#11, active, IPV4V6.

A data call with id `cid` is rmnet(cid - 1) (Android's radio log: cid 17 on rmnet16). The rmnet channels are SIT 181-210, so the internet PDN is channel 197.

UL goes on pktproc UL queue 1 (2 KiB buffers; queue 0 carries TCP ACKs only on this DT). The descriptor is {data_size = length + 76 (pktproc_ul_padding_required), total_pkt_size, the buffer's CP address, last_desc 1 (the end bit is the AP's), lcid = the call's channel}. Then fore + 1 and SEND_DATA (G#81) with the doorbell. Android's own UL packets (a kprobe at `pktproc_send_pkt_to_cp`: skb data at +G#E0, the channel in the skb cb at +G#48) are plain IP on channel 197, the same framing.

The first round trip: an ICMPv6 echo request from the call's own address to 2001:4860:4860::8888 came back as an echo reply on DL queue 0, channel 197, 63 ms later. A router solicitation sent at the same time (from fe80::<the network's interface id>) got no advertisement in 30 s, and none came unsolicited. The address in the data-call reply is already global, so none is needed.

**Next:** an IP stack on top of these two queues (ferros's `ip` server over rmnet instead of WiFi), and the other PDNs only if something needs them.

## 2026-10-29 late: the modem as a service, and IP over cellular (IPv6 and IPv4)

`diag modem up` brings the CP through the cold boot and the handshake, then leaves a service running from the kernel's service loop (`modem::service_poll`, one pass each loop, under the kernel lock). The service registers, sets up the internet call, answers the CP's file and service requests and keeps the DL rings drained. `diag modem state` shows the registration, the call (never its addresses), the packet counts and the queue pointers; `diag modem down` stops it and powers the CP off.

The call's packets reach processes through the `rmnet` object. In this first phase the kernel answers it itself (process.rs `Object::Rmnet`, granted as `Use(b"rmnet")`, home slot 52). Phase 2 moves the modem into its own driver process, which will serve an `rmnet` endpoint with the same three requests:

| Request | Reply |
|---|---|
| `[1]` + IP packet (send) | `[0]` sent, `[1]` UL queue full, `[2]` no call, `[3]` bad |
| `[2]` (receive) | the oldest DL packet, or empty |
| `[3]` (info) | 43 bytes: flags, MTU, IPv4, IPv6, then one DNS server per family |

**DL comes down two ways.** An ICMPv6 echo reply came through pktproc DL queue 0, but the answers to UDP DNS queries came as SIT frames on the legacy RAW ring, on the call's channel (197). Both are queued for `rmnet`. Until the RAW-ring frames were taken, every DNS query looked lost: `diag modem probe` (an echo and two DNS queries sent from the kernel, the answers logged by shape) and the per-channel ring counts in `diag modem state` found them.

**The data-call reply, its tail** (offsets into the whole message):

| Offset | Field |
|---|---|
| G#E | call id |
| G#10 | PDP type |
| G#11 | IPv4 address |
| G#15 | IPv6 address |
| G#25 | 3 (both families) |
| G#26, G#3A | two DNS entries of {IPv4 4, IPv6 16} (Verizon: 198.224.166.135 and 2001:4888:53:ff00:524:d::) |
| G#8B | MTU (u16, 1428) |

**The IP process** (`payloads/ip`) now has two links:
- WiFi's `wlan` (Ethernet).
- The call's `rmnet` (raw IP; addresses and DNS from the call; no ARP, ND, DHCP or SLAAC).

Routing:
- Traffic leaves on WiFi when WiFi has an address of its family, otherwise on cellular.
- Link-scope and multicast traffic stays on WiFi.
- A TCP connection keeps the link and source it opened on.
- What leaves on the cellular call goes out with TTL and hop limit 64, what leaves on WiFi with 65 (owner, 2026-12-12; 63 on both from 2026-10-19 until then).
- `udp` request 9 (LINK) forces cellular-only or WiFi-only for tests.
- INFO reports the effective addresses and DNS, with the call's IPv6 DNS server and a cellular flag appended.

A CALL can carry `CALL_LIVE` (bit 63 of the reply length): it fails at once, instead of waiting forever, when no live process serves the endpoint. ip uses it for `wlan`, so a boot where the WiFi driver failed leaves ip on cellular instead of hung, and it asks the driver again every 16 s.

`httptest` looks up AAAA first, over the IPv6 DNS server when there is one, then A. On the device, fetching fgtw.org over plain HTTP:

| Link and family | DNS | Connect | Result |
|---|---|---|---|
| Cellular, IPv6 | 38 ms | 23 ms | 200 OK |
| Cellular, IPv4 | 33 ms | 25 ms | 200 OK |
| WiFi, IPv6 | 39 ms | 28 ms | 200 OK |

All three bodies have the same hash.

The partfs readers now take the kernel lock per UFS command (or per short lookup), so the modem service's file reads no longer race the vault's commands from syscalls.

**Next:**
- Bring the service up at boot.
- Re-establish the call if it drops.
- Phase 2: the modem as its own driver process.

## 2026-10-29 night: the modem moves out of the kernel (Phase 2)

The modem is now its own driver process, `payloads/modem`. It runs the same bring-up and service, proven in the kernel the same evening, on the process's own grants. `tools/husky-modem.sh` spawns it.

The driver's grants:
- **Hardware:** PCIe ch0's blocks, the CP's config space and BAR window (the doorbell), HSI1's CMU, system registers, GPIO, SysMMU and S2MPU, the alive GPIO bank, and the PMU through EL3.
- **DMA:** three windows of the modem's shared memory, now EL0-accessible Device memory in the static cache map (cachemap.rs `MODEM_WINDOWS`): pktproc, IPC, MSI.
- **Partitions:** `modem_a`, `efs`, `persist`, `modem_userdata`, `vendor_a`.

It serves `rmnet` to the IP process with the requests the kernel answered in Phase 1, plus STATE (4) and DOWN (5). Its input selects the mode:

| Input | What it does |
|---|---|
| empty or `up` | bring up and serve |
| `off` | power the CP down and exit |
| `sN` | the staged diagnostic, then exit |

New kernel pieces:
- `Grant::Part`/`Object::Part`: read-only files on a named partition. partfs.rs `part_call` answers [1] path → size and [2] offset path → up to 1 MiB, with the last file kept open, so the 98 MB MAIN is mounted and walked once. Spawn kind 10, `bridge spawn --part`.
- The hardware registry's ch0 and HSI1 entries.
- The three DMA windows.
- MMIO reads of an EL3-written block (the PMU) now go straight to the register. EL3's path refused the driver's read of the HSI1 power-domain status with −22, which the kernel's own drivers always read directly.

The driver's `priv_rmw` reads its write back, since the kernel's EL3 write path returns no status. From a reset, the PCIe isolation bit read G#C0 before and held after.

What stays in the kernel is `modem::read_board` (the handover block at boot, from ABL's device tree) and `diag modem hwcfg`. The kernel's stages, its service, the kernel-answered `rmnet` object and `platform::priv_rmw` are gone.

Verified from a reset: the driver's cold bring-up went through link up, START and the handshake, registered on NR at 15 s and had the data call up at 20 s. ip took the call, and httptest fetched fgtw.org over cellular IPv6 and IPv4 through the driver: 200 OK, the same body hash.

**Open:**
- Init does not start the driver at boot yet (spawn it with `tools/husky-modem.sh`).
- A dropped call is not re-established.
- The 98 MB download holds the kernel lock a chunk at a time, about 30 ms per MiB, so other processes' syscalls wait during those seconds.

## 2026-10-31: the downlink stall was the CP's link power handshake

About one cellular fetch in fifteen stalled: the HTTP request went up, the reply waited in the CP, sometimes for 37 s, and then came down in a single burst, released by whatever the AP next sent (often the service's 64 s registration poll).

These were ruled out by measurement:
- TTL 63 against 64.
- AP2CP_WAKEUP, which was high.
- Link power management: the link was in L0 with ASPM off.
- Notifying the CP when buffers are given back: Linux does not do it either.

Android showed what was missing. Under the same fetches it never stalled: 60 of 60, at most 560 ms (busybox wget by address, the same Cloudflare servers). Kprobes on `s51xx_pcie_send_doorbell_int` showed a second doorbell next to the message one: G#1_000E, `intval_ap2cp_pcie_link_ack`, rung from `cp2ap_wakeup_work`.

The handshake is this:
- **The CP goes idle:** it drops CP2AP_WAKEUP. Android waits 30 ms, then, if CP2AP_WAKEUP is still low and nothing is pending to go up, it lowers AP2CP_WAKEUP and powers the link off (`cp2ap_suspend_work`, then `s5100_poweroff_pcie`).
- **The CP has data for the AP:** it raises CP2AP_WAKEUP. Android powers the link on, restores the endpoint, raises AP2CP_WAKEUP and rings the link ack (`s5100_poweron_pcie`).

Ferros kept the link up and never answered. A CP that had dropped its line sat half-suspended, and did not raise it again for downlink until an AP doorbell came.

The driver now does the same in `Online::step`:
1. **Watch:** read CP2AP_WAKEUP each pass.
2. **Suspend:** after 30 ms idle with every TX ring and UL queue drained, lower AP2CP_WAKEUP and drop the link (`suspend`: the boot path's `link_down`).
3. **Resume:** on a rise with the link down, raise AP2CP_WAKEUP, retrain the link, set the endpoint up again and ring the link ack (`resume`: the boot link cycle's steps). On a rise with the link up, just ring the ack.
4. **Sending while down:** raise AP2CP_WAKEUP, wait for the CP's rise, and resume first (`ap_wake`, called by every send). Nothing reaches the CP's BAR while the link is down; the controller's own registers are left alone too.

Measured afterwards: 209 of 210 cellular fetches good, at a median of 1.1 s and at most 2.1 s, with no stalls. The one other run completed with a different page from the server. That run saw 298 link acks and 294 suspends, and no faults.

Two earlier half-steps are also kept, since both copy Android: SEND_DATA after taking downlink, and the link ack on every rise.

## 2026-11-11: the bring-up at the CP's pace, not the AP's

On the Pro the boot channel took MAIN (G#5DA_0C00 bytes, 1998 frames) in 15,445 ms, about 6 MB/s, and the whole bring-up to INIT_END about 21 s.
Android does the same download in under 1.5 s: in the Linux boot log the link comes back from the cycle at 6.927 s, and cbd's IOCTL_COMPLETE_NORMAL_BOOTUP (sent after START) comes at 8.442 s, so TOC, MAIN, VSS, APM, the three NV sections and START all fit in 1.515 s, at least 65 MB/s.
The CP's own turn per 48 KiB frame is therefore under about 0.7 ms, and the rest of ferros's 7.7 ms a frame was the AP's.

Where the 7.7 ms went, derived from the code and the earlier measurements:
- **The ring copy, about 5 ms.** Every byte went into the TX ring as its own store, and the modem's windows are Device-nGnRnE (cachemap.rs `device_el0`): no store gathers with another, each waits for its write response, and each also looked its window up and took a `%` of the ring's length. 49,152 stores at about 110 ns.
- **The read, about 1.5 ms.** partfs read ext4 a 4 KiB block a UFS command (about 117 µs each, the "30 ms per MiB" noted above): 13 commands a frame, into a fresh bounce the driver then copied.
- **The wait, up to 0.2 ms more than the CP needed.** The answer was looked for every 200 µs, and each answer wrote a console line and cleared the MSI status (two syscalls).
- None of it overlapped: read, copy, publish, wait, one after the other.

Besides the download, `power_on` watched the CP's pins for a fixed 3 s in every bring-up (a stage-1 diagnostic left in the service path), where Linux waits for nothing (power_on_cp returns in 57 ms; register_pcie's 200 ms sleep follows, and ferros keeps it).

What changed:
- **Words, not bytes.** A frame is assembled in ordinary memory as 8-byte words (the header, command and body of a data frame are exactly 24 bytes, so its data lands on a word) and goes into the ring a word a store (hw.rs `win_write_words`): an eighth of the bus transactions.
- **Pipelined, still stop-and-wait.** Frame k+1 is read and written into the ring past the head right after frame k is published, and published the moment k's answer comes; the CP reads only up to the head, so it sees one frame at a time as cbd sends them. A frame costs the longer of the CP's turn and the AP's, not their sum.
- **One read a frame, straight into the frame.** The kernel's partition read already starts at any offset, so the driver's block-aligned bounce is gone; and partfs reads an ext4 file in UFS runs (up to 1 MiB a command thru the vault's run bounce, `process::ufs_read_run`), with 1 MiB a call once runs are on.
- **Answers seen within 4 µs**, no console line and no syscall per frame; one line per section instead: frames, ms, and the split into reading, copying into the ring and waiting for the CP, then MB/s. A section whose wait is most of its time is at the CP's pace; one whose copy is most of it wants the ring mapped Normal non-cacheable (Android maps IPC cached with IOCC, the packet regions write-combine: shm_ipc.c `cp_shmem_get_nc_region`).
- **No fixed 3 s after power-on:** the watch ends when PS_HOLD rises (stage 1 alone still watches 3 s).
- **A timeline line at the end of every bring-up** (ms from power-on to link up, CP ROM done, link cycled, firmware and NV loaded, INIT_END), and the registration and data-call lines carry their ms from power-on too.

Expected, not yet measured: MAIN in about 1.5-2 s (1998 frames at the longer of the CP's ≤ 0.7 ms and the AP's ~0.2 ms read plus ~0.7 ms of word stores), the download about 2.5 s with its 500 ms opening pause, INIT_END about 3.5 s from power-on instead of about 21.
After INIT_END the service's RIL steps run on fixed times (radio on at 3 s, UICC 6.2, profiles 6.5, allowed networks 6.8, the radio cycle at 9 and 9.5 s), so registration lands about 10-11 s after INIT_END and the data call about 5 s after that (the CP and Verizon's PDN setup). The fixed times are the next thing to make event-driven, once a console log shows when the manifest handshake and the first registration actually come.

## 2026-11-12: the ring write-combined, the read beside it, no pin watch, the radio set up on the CP's answers

Measured on the Pro after the change above: MAIN in 3683 ms (reading 1161, into the ring 1857, waiting for the CP 12), 26 MB/s; the whole download 3911 ms; the bring-up's timeline link up 3533 ms, CP ROM done 3584, link cycled 3770, firmware and NV loaded 8212, INIT_END 8595.
The data stack registered 7982 ms after INIT_END (home, NR), the data call was up at 8623 (17218 ms from power-on), and then the radio cycle at 9032 threw both away: registration 00 00 00 14, then 00 00 00 0E, the call lost, home again at 11786 and the call back at 12553 (21149 from power-on).
So the CP waited 12 ms in 3.7 s: every millisecond of MAIN was the AP's.

What changed, and why:
- **The TX ring is Normal non-cacheable** (kernel cachemap.rs `MODEM_TX_NC`, a level-3 table for the IPC window's first 2 MiB): IPC + G#3000 to IPC + G#20_0000, which only the AP writes and the CP only reads. A run of word stores now gathers into bursts; Device-nGnRnE sent each 8-byte store alone and waited for its write response, about 150 ns each. The cursors, message words and handover block (the first G#3000) and the RX ring stay Device, so every read of what the CP wrote is still fresh and ordered. The ring's stores reach memory before the head moves by the `dsb sy` that `publish` and `ring_frame` already had, and the ROM image (inside the same span) before its doorbell by `rom_boot`'s. Android maps all of IPC Normal cacheable with PCIe IO coherency (`region,cached = <1>`, `cp_shmem_get_region`), and `txq_write` is a memcpy with a barrier only before the head; write-combining is what cpif gives every region it maps uncached (`cp_shmem_get_nc_region`, `pgprot_writecombine`).
- **The read runs beside the frames** (modem.rs `Feed`): a reader thread reads `modem.bin` from MAIN's start to APM's end (they lie back to back in TOC order) in 1 MiB calls, each one UFS run (the kernel's largest, `PART_CHUNK_RUNS` = ferros_hal `RUN_MAX` blocks), into four 1 MiB buffers in turn, starting during the download's 500 ms opening pause. The frame loop copies each frame's bytes out of them and waits only if it catches the reader up; one line after APM gives the reader's own time and call count. 98 calls replace 1998, and none of them is on the frame loop's time.
- **No pin watch after power-on.** PS_HOLD reads 0 on husky at every look (before the ROM stage, after it, after INIT_END), so the watch "until PS_HOLD rises" always ran its full 3 s. Linux reads PS_HOLD only to print it (`print_mc_state`): power_on_cp returns 57 ms after it starts and the endpoint is enumerated 250 ms later (Linux log: power_on_cp 6.364 s, CP_WRST_N high 6.421 s, s51xx probe 6.671 s). The bring-up keeps Linux's 200 ms before the PHY; stage 1 alone still watches 3 s.
- **The radio's setup runs on the CP's answers** (modem.rs `ril_step`), in the order the timers sent it: SIT_GET_RADIO_POWER at INIT_END (Android's RIL writes within 3 ms of INIT_END, Linux log 8.824 / 8.827 s; asked once more at the CP's first modem-service message, 1.2-1.6 s after INIT_END, if unanswered), its answer → the radios on (both stacks) and the SIM status, the data stack's G#4602 → the manifest (as before), the manifest's answer → UICC subscription, its answer → the six data profiles, the last one's answer → the allowed networks, its answer → preferred data modem and PS service. The stage logs show each answered in milliseconds (GET_RADIO_POWER 2 ms, SET_RADIO_POWER under 200, manifest, UICC and allowed networks within 3), and G#4602 came right after the radio-on answer on every run, so the radio on is what brings it.
- **No radio cycle.** It went in on the theory that the first power-on predated the carrier pack; the run above registered and had its call before the cycle, which then cost 3.9 s and the flapping. The read-only queries of stage G#10 stay in the stage diagnostics only (the service never read their answers).

Expected, not yet measured (ms from power-on):

| Step | Before | Expected | What sets it |
|---|---|---|---|
| link up | 3533 | about 350 | Linux's delays: the power sequence 120, then 200, PHY and link about 30 |
| CP ROM done | 3584 | about 400 | the CP (44 ms) |
| link cycled | 3770 | about 590 | the CP raising CP2AP_WAKEUP (about 100 ms) |
| firmware and NV loaded | 8212 | about 1600-2500 | 500 ms opening pause (ours, unproven either way), then MAIN at the CP's pace: under 0.7 ms a frame by Android's 1.5 s download, so at most 1.4 s, perhaps much less; the ring copy about 25-100 µs a frame and the read hidden |
| INIT_END | 8595 | about 2000-2900 | the CP: START to INIT_START 374 ms |
| allowed networks sent | INIT_END + 6801 | INIT_END + about 200 (up to 1800 if the first question is lost) | the CP's answers; the manifest about 130-190 ms after the radio-on |
| registered | INIT_END + 7982 | allowed + 1.2-3 s | Verizon and the CP's cell search (1.2 s measured, with the radio on for 3.8 s already; from a radio just on it may take longer) |
| data call up | 17218, lost, 21149 | about 4500-7500 | Verizon's PDN setup, 640 ms measured |

What is left that is not Verizon's: the 500 ms opening pause (no event from the CP's bootloader is known to replace it), Linux's 200 ms after power-on, and the CP's own turns.

## 2026-11-13: nothing to the CP before it speaks (the 8a)

On the 8a (akita) the build above came up to INIT_END and then got nothing more from the CP: SIT_GET_RADIO_POWER unanswered, no modem-service or remote-file frame, VSYS_PWR_MODEM 584 mW dark where the older driver drew 22.
The older driver (its radio commands at fixed times) worked on the same device and kernel.

Measured with a watch of the link's shared words after INIT_END (`Online::early_watch`, one line at each change until the CP's first frame):
- The question went into the FMT TX ring 1 ms after INIT_END (fmt tx head A#24) and the CP never took it: the tail stayed 0 for 15 s, as did every frame after it (head A#168 by then).
- cp2ap_msg stayed at PHONE_START (G#C8), never moving to G#83; the RX rings stayed empty; the link stayed up with CP2AP_WAKEUP high. The CP had not crashed (no CRASH_EXIT, cp2ap_status 0) and was not waiting on the link.
- With the question held until the CP's first frame (its modem service's property write, 1.29 s after INIT_END, the moment cp2ap_msg goes to G#83), the same build ran the whole setup by 1.77 s: radio on, the manifest, UICC, the profiles, the allowed networks, data on. VSYS_PWR_MODEM 30 mW dark.
- The other change of that build suspected, no wait after power-on, was not it: the failing and the working runs both had the CP at INIT_END 3.1 s after power-on.

So the 8a's CP (its firmware g5300o, akita's own) takes a request written that early as the end of it and takes nothing after.
Why Android's RIL can write 3 ms after INIT_END on husky (the Linux log above) is not known; the CP's own first frame is a signal ferros can see.
Now (modem.rs `cp_spoke`): nothing is sent to the CP after INIT_END until a first frame from it, on any channel of either ring; the radio's setup opens then (SIT_GET_RADIO_POWER), the rest on its answers as before, and the registration poll waits for it too.
On husky this changes only the moment of the first question: the modem service's first message came 1.2 to 1.6 s after INIT_END on every run there too, and until 2026-11-12 the question went at 2 s.

The 8a registers on nothing with either driver (stack 0's confpack "wildcard_simless", stack 1's "wildcard"; the older driver reaches 1400000E on stack 0, emergency only), so the registration and the data call are the Pro's to show.

## komodo: the S5400 (started 2026-12-26)

komodo's modem is an S5400 with an S5910 clock chip beside it, on the same PCIe channel 0 at the same controller addresses as husky's S5300, with the same three shared-memory carve-outs. Linux's driver for it is public (the `s5400` radio module, caimito branch) and is the same cpif family as the S5300's, so the bring-up is husky's with these differences, each measured on the device on 2026-12-26 by the staged run (`sN` as the driver's input, hand-spawned; komodo keeps no modem capsule yet, so init starts none).

- **The lines.** Eleven of the CP's lines sit in blocks shared with other parts (PERIC0 gpp8, gpp12, gpp16; PERIC1 gpp21; the far alive bank gpa5), so the driver is not granted those blocks: the kernel holds them and lets the holder of the link's controller grant reach those pins and no others (SYS_LINES, kernel modem.rs `line_word`; the driver's `Pad` table picks the pad by board). AP2CP_WAKEUP gpp16-0, DUMP_NOTI gpp16-1, AP_ACTIVE gpp16-2, CP_WRST_N gpp16-3, CP_PWR gpp12-2, NRESET gpp12-3, PM_WRST_N gpp8-3, PARTIAL_RST_N gpp21-6 (komodo alone, driven high at power-on), PS_HOLD gpa5-0, CP2AP_WAKEUP gpa5-1, PHONE_ACTIVE gpa5-2; CP2AP_WRST_N gpa7-3, PERST gph0-0 and CLKREQ gph0-1 lie in blocks the driver holds.
- **Power-on** is husky's sequence on those pins. PS_HOLD and PHONE_ACTIVE stay low after it and thru the ROM stage; the link training is the proof the CP is up (L0 at Gen1 7.5 ms after the PHY is configured, the PHY code unchanged).
- **The S5910.** Linux runs its SPMI turn-on sequence (bit-banged on gpa3-2 and gpa3-3) only when the AP resets a CP it has powered before. From a cold start, and after power cycles of a CP that never ran its main firmware, the ROM answered without it (nine cycles in one boot). Unbuilt; whether a CP that has run needs it is not measured.
- **The endpoint.** Vendor and device G#A5A5144D. BAR0 is a real 64-bit BAR and the tree names no doorbell address: the doorbell is BAR0's start, placed at G#4040_0000 (bus and CPU alike on zumapro), where it read back.
- **The ROM takes two images.** BOOT (G#21C00 bytes in the g5400c-251201 radio) is the first loader, padded, then the bootloader, whose header carries the bytes `daeh` 8 bytes in (the split found by that, G#B400 and G#16800, the sizes Linux's log names). First image: boot_stage G#1FFF then G#3FFF in 26 ms. Second: G#7FFF then G#FFFF in 99 ms. Done is G#FFFF, not the S5300's G#3FFF.
- **The link cycle** is husky's: CP2AP_WAKEUP rises, the link comes back (status G#30210000), the acknowledgement is rung.
- **The download.** The TOC is acked as on husky. The sections go in the TOC's own order under their TOC numbers: PSP 2, MAIN 3 (its CRC frame G#A331, answered G#C330), APM 4, VSS 5, DBGCORE 6, all acked; MAIN's 86 MB in 831 ms. MAIN sent first, husky's order, is not answered.
- **The RF configuration.** The radio image (the modem partition's ext4, `/images/default/`) carries `hardware_config.json`, a table of boards, and its RF_CFG files gzipped (komodo's image holds 31, 1.7 MB each, 3.3 MB open: the TOC's size for RF_CFG). cbd reads the JSON at every boot, matches platform, product, stage, major, minor, rf_sub and rf_sku (the handover block's project_id, reserved0, reserved1, major_id, minor_id, rf_sub and modem_sku, as `diag "modem hwcfg"` prints them: 6, 8, 6, 1, 0, 1, 0 on this komodo), and takes the row's file, its `rfid` for the block's rf_config (G#2C) and its `hwinfo` for the block's revision (G#08). ferros reads no JSON on the device (owner, 2026-12-26): tools/modem-rfcfg reads the table on the host once per radio image and writes a small VSF (ferros_kept rfcfg.rs: the file's name, rfid, hwinfo and the JSON's BLAKE3), kept under `modem.rfcfg` (`ferros-bridge store put modem.rfcfg @rfcfg.vsf`); the driver hashes the partition's JSON, takes the values only when the hash is the kept one, opens the gzip (deflate by miniz_oxide, the trailer's CRC-32 and length checked) and refuses with the reason otherwise, before the ROM is given anything. This komodo's row: rfid A#225, hwinfo A#321, the same two numbers cbd's own log of the device names. The driver gets the `modem` store scope from a hand spawn's `--store modem`; init's grants page has no room for it yet.
- **After the image's sections** the bootloader takes RF_CFG, NV_NORM, NV_PROT and REPLAY (efs's nv_normal.bin and nv_protected.bin, modem_userdata's replay_region.bin, G#80000 each), each under its place in the TOC: 7, 8, 9, 10. The TOC's own number for REPLAY is 9, NV_PROT's; cbd's stage table is filled by position (its log: "REPLAY index(9) is the same as NV_PROT, add stage count", "stage=10, name:REPLAY"). Sent under 11 the CP answered the start and the data and never the end. All four taken on the device 2026-12-26, TOC to the last answer in A#1086 ms; cp2ap_msg reads G#83 from the first of them on.
- **START and the handshake** are husky's: G#A400 answered G#C400, PHONE_ACTIVE rises 216 ms after, INIT_START (G#C1) answered with PIF_INIT_DONE, PHONE_START (G#C8) with INIT_END; the CP's capabilities read G#7. The packet processor's layout is husky's to the byte (Linux's log of the device: version 2, four DL queues of 3456 descriptors, two UL queues), so nothing was changed for it. From power-on to INIT_END: 2.8 s.
- **The SIT service answers** on both stacks (channels 245 and 246): IND_RADIO_READY, GET_RADIO_POWER, SET_RADIO_POWER, the SIM status (stack 245: no card; stack 246: a card with no application, the eUICC with no profile enabled).
- **The two interrupt lines.** The MSI's is husky's (SPI 416: the device's tree, G#1A0). CP2AP_WAKEUP is gpa5-1, EINT 51 of the far alive block, SPI 61 (the tree: gpa5's `interrupts` from G#3C); its three interrupt words (ECON G#154E_0700, EMASK G#154E_0900, EPEND G#154E_0A00) are reached thru the kernel like the lines, the pin's bits alone. The service waits on both with no timer.
- **The link's suspend needs PME_Turn_Off.** The S5400, online, lost PHONE_ACTIVE after the first idle suspend when the link was dropped as on husky (PERST with no word before it). With Linux's first step of `exynos_pcie_rc_poweroff` before PERST (ELBI G#6C, G#3BC, PME_Turn_Off at G#118, the acknowledgement in IRQ0 bit 29, then L2) every drop is acknowledged and reaches L2, and the CP lives thru the suspends (twenty in a run). On komodo alone for now: not run on husky or akita.
- **Open: the CP goes down some 70 s after the radio is switched on.** With no profile it finds a network for limited service (PS registration G#1400000E on stack 245) and asks the AP for UE capability files on channel 132, which on this firmware is Pigweed RPC (packets {1 type, 2 channel, 3 service, 4 method, 5 payload, 6 status, 7 call}): service G#E62D33E2, method G#5B7866DA, payload {1 size A#500000, 2 block size A#4000, 3 directory 1, 4 file name, 5 a filter (bands by MCC, at most A#1000 combinations)} for `lte_400907661.binarypb`, `ap_plmn_mapping.binarypb`, `TMO_161188316497830.binarypb`. The files are on vendor, `/firmware/uecapconfig/` (1400 of them), not in the modem image as husky's are. In six runs PHONE_ACTIVE fell between 64 and 85 s after the radio went on, about when the network is found (IND_NTW_STATE_CHANGED at 80 to 85 s where it was logged), whatever the requests got: nothing (stage 10: asked at 70, 75 and 80 s, down by 85 s), an empty RESPONSE as a temperature report gets (the service: down by 68 and by 76 s), or a RESPONSE with status 5, not found (asked at 3.6 s on a warm CP, down by 78 s). So the files are taken to be needed once a network is there; that is a reading of the timing, not shown. One try at the answer (blocks {1 offset, 2 data, 3 result, 4 last block} as SERVER_STREAM packets, type 7, then a RESPONSE) was refused block by block with CLIENT_ERROR (type 4) status 9, and the CP asked for the same file again; it was up at the end of that run, 10 s after its first request. Android's shared_modem_platform answers with writes at offsets and a finish message, and filters a carrier's file by the bands asked ("[UECAP] Failed to write: offset", "Failed to sent finish message", "Respond with filtered content"); neither the packet form nor the filter is decoded, and a capture of channel 132 under Android on this device would settle both. With the radio left off (stage b), or on with none of the later setup (stage c), the CP stayed up for the 90 s watched.
- **Open: after a CP that went down by itself, the ROM stage fails** (boot_stage stops at G#1FFF or G#7FFF) on every later power cycle by the driver, until the device restarts. Linux runs the S5910's warm reset sequence over SPMI after its reset line (cp_pmic.c `pmic_warm_reset_sequence`); not built.
- **Not built yet:** the UE capability file service on channel 132, the S5910's warm reset, the driver under init (its grants page has no room for the `modem` store scope).

### The UE capability file service, built (2026-12-26, later)

The names come from Android's /vendor/bin/shared_modem_platform on komodo: Pigweed's 65599 hash of `gems.uecap_file.UecapFileService` is the service the CP names (G#E62D33E2), and of `Read` its method (G#5B7866DA); the temperature reports are `gems.gtemperature.RpcService` `SendTemperatures`.
Its handler there, read from the machine code: the file from /vendor/firmware/uecapconfig written to a server stream in blocks of the request's block size, each a message {1 data}, then the call finished with a status, tried up to four times a tenth of a second apart; a file longer than the request's first number is cut to it.
No filter is needed for a first answer: Android's own log of this device shows the request with a 30-byte filter answered with all 125955 bytes of the file.
What was wrong before: the driver answered every channel 132 request with a bare response, which for a read ends the call with no file in it.
Built (modem.rs `gipc_file_read`) and run on komodo: ap_plmn_mapping.binarypb (2966 bytes) and lte_400907661.binarypb (97025 bytes) are sent whole about 2 s after INIT_END and neither is asked again, where each was asked again every five seconds before.
The carrier file comes about 70 s in (ATT_252479922701842.binarypb, 125955 bytes).
In the staged run (stage G#11, 108 s, no link suspends) the stage's five-second pass answered its first call too late (the CP refused all 32 blocks, CLIENT_ERROR status 9, and asked again), took the answer to the second call with no refusal, registered for limited service on stack 245 (G#1400000E) and PHONE_ACTIVE was still 1 at the end of the watch: the first run in which the CP outlived that moment with its requests answered.
In the service (`up`, link suspends on) the same file was sent whole at 69.55 s and PHONE_ACTIVE fell 450 ms later, 312 ms after a link suspend.
So what is left of the first open problem is in the service's link suspends around the time the CP finds a network, not in the files; not measured further.
Also seen: the driver hands the CP husky's Verizon carrier manifest by its hash, which komodo's vendor image does not hold (its remote-file open fails, "not found"); komodo's own names are in its manifests_symbolic_link_mapping, and which one Android sends with no profile is not read yet.
The eUICC answers on komodo: GetEuiccInfo1 over stack 246 came back whole (100 bytes, status 90 00); stack 245 refuses the channel's open (CP error 11), as on the Pro.

### The fall is this device's under stock Android too (2026-12-26, evening)

Stock Android started from RAM on komodo (owner: "You can start Android fo sho"), its radio log and a bugreport kept under /mnt/Harbor/Android/komodo/captures-2026-12-26.
Android's own service answers the same reads the same way: ap_plmn_mapping and lte_400907661 whole right after the CP is online, then the carrier file about 61 s later, whole, filter or not (TMO_161188316497830.binarypb, 44858 bytes, "Requested with payload size: 30", "Successfully sent44858 bytes").
And the CP goes down there as well: STATE_CRASH_EXIT 245 ms after that file was sent (15:30:17.771 to 15:30:18.012), 33 times in the bugreport's radio log, a loop of about 80 s.
The kernel's lines each time: `cp_active_handler: new_state = CRASH_EXIT` (PHONE_ACTIVE fell, no crash message from the CP), `cp2ap_cp_wrst level is low before warm reset`, then the S5910's warm reset sequence, after which the CP boots again; cbd's dump fails and a user build writes no crash reason.
The capture of 2026-12-22, before any ferros modem work on this device, holds the same: the ATT file asked at 02:30:18.553, "CP status CRASH" at 02:30:18.856.
So the fall about 70 s in is not ferros's link suspends or its answers: this device's CP resets itself a quarter second after it takes its carrier file, with no profile on the eUICC, under Android's own stack.
Why is not known (the CP's reason needs its crash dump, which wants root or a debug build); what Android has that ferros lacks is the recovery, the warm reset and a fresh boot each time.

### The fall follows the link drop (2026-12-26, night)
The section above is half withdrawn: the fall is this device's under Android too, but it is the link's suspends that bring it on, under both.
Five runs of the service on komodo, each from a cold start where the CP had fallen before, the carrier file answered whole unless said:

| Run | Link suspends | The carrier read | The CP |
|---|---|---|---|
| 0 | as built (30 ms idle) | told not found | fell at 78.0 s, 1.3 s after the read, A#996 ms into a link drop |
| 1 | none | whole (TMO) | registered at 80 s (PS state G#1400000E then G#14000015), signal reports every 20 s, up at A#300 s when the run was ended |
| 2 | none until A#150 s, then as built | whole (TMO) | registered at 85 s, fell at 154.0 s: the second drop, A#1869 ms in, CP2AP_WAKEUP never raised |
| 3 | none; from A#150 s AP2CP_WAKEUP alone goes low at each idle, the link left up | whole (ATT) | registered, the line low A#23 times, up at A#264 s |
| 4 | none (the komodo gate, as committed) | whole (VZW, twice) | registered at 94 s, up at A#230 s |

So the carrier file's content is not it (run 0), the CP's leave to sleep is not it (run 3), and a link that is never dropped keeps the CP up and registered (runs 1, 3, 4).
The nineteen drops before the CP had a network did it no harm in run 0; the drops after it had one killed it within two seconds (runs 0, 2).
Android's kernel log fits: the link resumed (L0) 350 ms before its crash to carry the carrier file, and its driver drops the link again after 30 ms idle.
What is not found: which step of the drop the camped CP cannot take (PME_Turn_Off and L2, PERST, the PHY's power-down and its reference clock), and why stock Android on this device has the same fall.
A guess, not measured: a camped CP with its link in L2 enters its deep sleep between paging occasions for the first time, and something that sleep needs is missing on this device.
The driver now leaves the link up on komodo (`link_suspends`), at the cost of the CP's deep sleep.
The order of the carrier the CP asks for changes by run (TMO, ATT, VZW): it takes the one it hears best at that moment.

### The drop split: PERST is the step (2026-12-27, night)
Two more runs of the service on komodo, link drops held off until A#150 s and then made with one step left out:

| Run | The drop | The CP |
|---|---|---|
| 5 | whole, but the PHY left powered | woke the link itself four times, A#1147 ms after each drop (once A#593), then fell A#296 ms into the fifth |
| 6 | whole, but PERST left high | did not fall: PHONE_ACTIVE high at A#268 s, A#117 s into one drop; it raised CP2AP_WAKEUP for nothing after it, not for itself and not in answer to AP2CP_WAKEUP (A#46 sends given up) |

So the PHY's power-down and its reference clock are not it, and with PERST never asserted the CP lives (and takes no further part in the link).
The camped CP wakes on its own about every 1.15 s when its link is down, and it lives thru some drops and dies in one (the second in run 2, the fifth in run 5).
Where in a drop the fall comes is not measured: the service saw PHONE_ACTIVE low only at its next pass, up to five seconds on, so the offsets noted that night (A#296, A#996, A#1869 ms) are when it was noticed.
A healthy CP can be stopped and started again by the driver with no cold restart (killed at A#20 s, started again: registered as before); only a CP that fell by itself fails the ROM stage afterwards.

What Android does that ferros does not, read from its kernel log and komodo's tree: before each CP power-on it writes the S5910's `on_seq` over a bit-banged SPMI bus (`s5910_bb`: clk gpa3-2, dat gpa3-3; the S5910 is target 5, registers G#211 = G#47, G#236 = G#0E, G#215 = G#7F, G#20E = 0), logging the chip's "DCXO LPM mode" as it goes: 1 after a CP has run, 0 after the writes.
Its writes are refused ("not acked") while the CP is off and taken inside the power-on that follows a crash; its warm reset of the CP's PMIC (target 0, G#675 = G#A1, G#67D = G#BE) is refused each time.

### The S5910's on_seq: a fallen CP starts again (2026-12-27, night)
The kernel has that bus (`diag spmi`, kernel/src/spmi.rs), and so does the driver (modem.rs `spmi_write`).
When the chips answer, measured on komodo:

| The CP | A read or write of either chip |
|---|---|
| off (the driver killed, PM_WRST_N low) | no answer: zeros, parity bad, nothing acknowledged |
| running | no answer: it is the bus's other master and holds the clock low (gpa3-2 driven high read low) |
| just fallen (within A#8 ms, and three minutes on) | no answer: a CP that falls takes its chips' power with it |
| powered by a start that then failed its ROM stage | answers: S5910 G#211 read G#47 with good parity after the write, the PMIC's G#30E read G#31, all four `on_seq` writes acknowledged |

What `on_seq` does, each case run on a CP made to fall by a link drop:

| After the fall | The next start |
|---|---|
| started again, twice, nothing written | failed both times: boot_stage did not reach its end, link up at A#394 ms and no more |
| `on_seq` written by hand between two starts | booted: ROM done A#528 ms, INIT_END A#2827 ms, registered A#78 s on |
| the driver's own power-on writing it (below), one start | booted and registered (PS state G#1400000E at A#83 s, G#14000015 at A#88 s), all four writes acknowledged |

So the cold restart a fallen CP needed was this sequence missing, and nothing else.
The driver writes it on komodo inside `power_on`, after PM_WRST_N and CP_PWR go high and before NRESET and CP_WRST_N: the one place the chips are powered and the CP is not yet running.
It does not cure the fall itself: with `on_seq` written at power-on and the link dropped from A#150 s the CP fell at A#160 s as before, so `link_suspends` stays false on komodo.
Not done: the service starting the CP again by itself when PHONE_ACTIVE falls (it still leaves the CP as it is and says so).

### The fall is this unit's eUICC (2026-12-27, afternoon)
Measured under stock Android on komodo all afternoon (the captures under /mnt/Harbor/Android/komodo/esim-capture-2026-12-27*, `b` to `k`): the CP falls only while the embedded SIM chip is alive.
The owner's answer on the unit: bought refurbished, it never held service under Android.

| The eUICC | The CP |
|---|---|
| alive, no plastic SIM | falls 25 to 85 s apart, 70 falls in half an hour in one boot |
| alive, airplane mode, WiFi on | falls every 50.7 s, 31 s after each start |
| alive, a plastic Verizon SIM in the tray | falls about every 24 s, neither line registers |
| hung (after `AuthenticateServer`, below) | no fall: 12 minutes in one boot, 23 in another, registered on Verizon LTE on the plastic SIM |

The chip hangs on ES10b `AuthenticateServer`, six times of the six it was sent: the first three chunks answer in about 20 ms each, the last never does, and 18 s later the CP fails the command (status 6F 00) and reports the card removed.
The secure element on the same chip dies with it (its reset over SPI times out from then on, where at boot it answered with its ATR), and both stay dead until a restart.
The first hang came on a boot with no CP fall at all, so the hang is the chip's own.
Android's eSIM app sends that command unasked: its discovery check (lpa.live.esimdiscovery.com, then lpa.ds.gsma.com) runs about a minute after boot and again when the setup screen opens, before any scan.
What changed nothing: a radio eight months newer (g5400c-260818-261007, flashed to `radio_b` alone and the first one put back), cpif's `s5100_wake_lock`, its `power/control` (unsupported there), airplane mode, and Google's whole factory image for CP1A.260505.005 with the data wiped.
A Verizon eSIM and a Hologram one both failed to download; nothing of either reached its server.
husky under the same Android build is the healthy reference: `AuthenticateServer` three times in a minute, a whole download, no CP fall in an hour.

So the fall about 70 s in, on this unit, is not the link drop alone: the link drop is what ferros could change, and the chip is what the unit has wrong.
The runs of 2026-12-26 where a link never dropped kept the CP up and registered with the eUICC answering, so the two meet somewhere not found, and it will not be found on this unit: it goes back to its seller.
Read the komodo sections above with that in mind when the replacement arrives: the fall, the failed ROM stage after it and the need for `on_seq` may all be this one unit's.

### The replacement unit: registered, a call up, and no fall (2026-12-31)
The replacement komodo (docs/BOOT.md) with the same radio (g5400c-251201) and the Hologram profile its chip kept thru the unlock's wipe.
The driver ran under init for the first time on komodo, from a cold start thru the seed.

- **Its board row is another.** `diag "modem hwcfg"` gives rf_sub 0 where the first unit gave 1 (6, 8, 6, 1, 0, 0, 0), so the kept choice was made again from this unit's own modem partition (read over the cable, `ferros-bridge part dump modem_a`): another RF_CFG file, rfid A#223, hwinfo A#321. The first unit's document would have been refused by nothing: the table's hash is the same, the row is not. A choice is a unit's, not a model's.
- **The vault scope under init.** The driver stopped before the ROM boot at every start ("no `modem` store grant"): init's grants page is full, so init had no slot to hand it. The kernel now hands the scope as the slot after the driver's last, to the server of `rmnet` at init's spawn and by name at its own restart (process.rs SYS_SPAWN, service.rs `shell_grants`), as it hands the identity service its facets.
- **The bring-up, ms from power-on:** link up A#413, ROM done A#564, link cycled A#901, firmware and NV loaded A#2641, INIT_END A#2866.
- **The line:** the SIM named A#2.8 s after the radio went on, the wildcard pack by the vendor image's own list (komodo's image carries the list; its id for the pack differs from husky's), the two UE capability files asked for and sent whole, the Hologram row's three profiles, attach message and mask G#3FE. Registered as a roamer on LTE (state 5, technology G#E) A#12.9 s from power-on, NITZ naming MCC 310, the data call up 6 ms after it was asked (IPv4, MTU 1500).
- **No fall.** The CP was still up and the service passing at A#273 s, where the first unit's fell between 64 and 85 s in every run. So the fall was that unit's chip, as the afternoon of 2026-12-27 read it. `link_suspends` is still false on komodo: the link drop has not been tried on this unit.
- Not done: traffic over the call alone, a download thru the relay on this chip, the link's suspend.


## The replacement's chip stalls on AuthenticateServer under ferros (2026-12-31)

Measured on the replacement komodo, cold thru the seed each time, the consoles kept under /mnt/Harbor/Android/komodo/replacement-2026-12-30/radio.

- **The network has a name now.** The driver says the operator's code as the stack registers: the Hologram line sat on MCC 310 MNC 410 (AT&T) as a roamer, its data call up, in each of four cold starts.
- **Short commands are answered.** After a cold start the chip answered GetEuiccInfo1 (100 bytes), GetEuiccInfo2 (183), the challenge (21) and the profile list (180) on stack 246, each within a second.
- **AuthenticateServer is not.** Its first three pieces of 255 bytes were each taken (status 90 00); the last piece got no answer in the driver's 8 s, and about 11 s after it was sent the CP answered it with error 2. After that the chip is gone: an open is refused (error 11) or gets no answer, a restart of the modem service does not bring it back, a cold start does. Three tries, three stalls.
- **What did not change it:** the unit's own DeviceInfo as its Android declared it the day before (its code, its capabilities, its IMEI: `esim-relay download --device`), and a channel of its own for each command as that Android opened them (its log: one open and close around AuthenticateServer, 430 ms for the last piece).
- **Not ferros either (the same evening).** Started from RAM with Google's boot image, this unit's own Android sent AuthenticateServer unasked (its discovery check) at 16:50:59: status 6F 00 came 18 s later and the next open was refused with SIM_ABSENT, the first unit's failure to the second. The same Android on the same chip answered that step in 430 ms on 2026-12-30 14:11, while the unit was still locked and not yet wiped.
- **A known fault of the model.** Owners of Pixel 9 devices report the same thing (AuthenticateServer 6F 00, then the eUICC gone; `*#*#4636#*#*` showing -1 bytes free), and the repair they describe is Google's own updater (`com.google.euiccpixel`, its `OtaUpdateMenu`) writing the ST54L's firmware again, which changes the EID and may erase the profiles; a relock is said to bring the fault back. Not tried here: it is the owner's to decide.
- **The pin is not it.** Driven as an output high for one cold start, the stall was the same.
- **Repaired by Google's updater (owner, 2026-12-31: "your call", the profiles cost nothing).** Under Android from RAM with root: `com.google.euiccpixel` D.2.0.22 (from Google's August 2026 image for the 8a, installed over the unit's D.2.0.18), opened as root at `.ui.OtaUpdateMenu` with `ro.build.type` and `ro.build.tags` set to eng, `ro.debuggable` 1 and SELinux permissive. Its dialog named the chip's firmware `GGL_P24_ST54L_GSMALIVE_DVT_CG7_TOKEN_PATCH` (patch 00020000) and the target `GGL_P24_ST54L_GSMALIVE_534-1.1_DVT_CG7_v2`, its one warning that the EID changes; the write took under three minutes and ended "Update complete". Android's own eSIM app was kept from the chip meanwhile (disabled, WiFi off across the start), since its unasked AuthenticateServer a minute after every start is what hangs a chip in this state.
- **After it, under ferros:** the chip holds two profiles that came with the firmware and none of ours (the Hologram profile it had is gone with the old EID). `esim-relay download` ran whole for the first time on this board: AuthenticateServer answered, twelve pieces, "installed". EnableProfile (ES10c, `BF31` with the ICCID and the refresh flag) answered ok, the card showed one application, and after a restart of the modem service the new line registered on MCC 310 MNC 410 with its data call up 70 s from power-on, one refusal (cause 11) from another network before it.
- Not done: the install notice is still on the chip (the server timed out on `handleNotification` twice), and Android's eSIM app is still disabled in that Android's data.
- **Read, not a cause yet:** komodo's board has a pin husky's has not, the secure element's chip enable (gpa0-1, `ese_chip_enable` in zuma-caimito-ese.dtsi), which Google's st54spi driver takes as an output driven high. Under ferros nothing drives it: the bank reads CON G#2020 (the pin in function 2, not an output) and the pin reads high.
- **The driver's two changes from this:** an answer from the chip that no exchange takes is said with what was awaited, and an exchange given up closes the channel it had open.

## Two Hologram lines at once under komodo's Android (2027-01-01)

Measured on the replacement komodo under its own Android started from RAM, the owner at the glass, the radio logs and cpif frame traces kept under /mnt/Harbor/Android/komodo/replacement-2026-12-30/android-2026-12-31 (radio-dual, radio-scan, radio-data, trace0 to trace6).
None of this is built in ferros yet; it is the reference to build from.

- **The second profile moved.** The owner deleted Hologram's second profile from husky under Android; `esim-relay download` then installed it on komodo under ferros. A profile never deleted (the one lost with the old EID) is refused by the server: "Profile has not yet been released."
- **Two lines at once.** With both profiles enabled, one on each port of the one chip, both stacks registered together: first Verizon (311-480, LTE channel 5230, band 13) and AT&T (310-410, channel 700, band 2).
- **Manual selection is honoured, on all three.** T-Mobile (310-260, channels 66686 and 67086, band 66) was taken by hand on either line in 5 to 10 s, Verizon in 14 s, and both lines sat on one carrier at once as readily as on two.
- **Codes a Hologram line is refused.** FirstNet 313-100 (AT&T's public safety network), 312-190 and 310-830: each answered error 41 (INVALID_STATE), the first in a second, 312-190 after 65 s. The last two stand in that Android's list of satellite networks.
- **The access point must be named.** Android's only entry for Hologram's home code (240-42) has an empty name, and every data call with it was refused with cause G#37 (multiple connections to the same PDN not allowed). With an entry naming `hologram` the call came up at once, and carried data on AT&T, T-Mobile and Verizon in turn.
- **Android's own switches, not the network's:** roaming is kept per profile, and a line with it off asks for no data call at all.
- Not done: the frames are not decoded. What ferros needs from them is the second port's enable, the scan, the manual selection, and the data call's access point.
- **First decode of those frames (trace6, the RCM ids as the CP took them):**
  - Manual selection is G#0705, 22 bytes: four bytes `0E 00 00 00`, then the network's code as six ASCII digits. A refusal is error 2 in the answer, and it is the whole of what Android calls INVALID_STATE.
  - Automatic selection is G#0704 with no parameters.
  - The scan starts with G#0734 at 334 bytes and is stopped with G#0734 at 22 bytes, first byte 2. Its results are not decoded.
  - G#0740 with one byte names the stack that carries data (0 for 245, 1 for 246): Android's SET_PREFERRED_DATA_MODEM.
  - **The second line needs no command of its own.** Android switched the profile on with the same EnableProfile (`BF31`, the ICCID, `81 01 FF`) that `rmnetctl` sends, but on stack 245: each stack's channel to the chip is one port, and a profile enabled thru a stack lands on that stack's port.
- **5G is the line's, not the tower's.** On LTE channel 66586 husky's Android on Verizon's own SIM reports EN-DC and NR available and shows 5G; komodo's Android on a Hologram line on that channel reports neither, in every one of 105 reports, with NR in its allowed types (G#403FE, the mask Android gives Verizon).
- **Under ferros the CP offers it unasked.** The driver now says the channel and the three flags of each registration change: husky on Verizon registered with technology A#20 on channel 5230, EN-DC available 1, DCNR restricted 0, NR available 1, and settled to technology A#14 with the flags still set. Whether a 5G carrier is then added is not read yet (the physical channel indication, G#0742).
- **Two lines registered under ferros (komodo, 2027-01-01, con-28).** The driver gives the other stack (channel 245) its own setup from its manifest's answer on: the SIM's applications, the line's data profiles and attach message, the allowed networks. Cold thru the seed with both Hologram profiles enabled: 245 registered as a roamer 22.9 s from power-on and 246 at 23.0 s, both on Verizon's channel 5230, and the data call came up on 246 at 23.1 s. Before it, 245 saw its SIM and never searched.
- Not done: the other stack's network is not named (the operator is asked for on the data stack only), it carries no call, and nothing chooses which stack carries data. Not run on husky, whose other stack has no SIM and so takes none of the new steps.
- **The network chosen by hand under ferros (komodo, 2027-01-01, con-30).** `rmnet` G#18 and G#19 send a stack SIT_SET_NET_MANUAL with a code, or SIT_SET_NET_AUTO with none (`rmnetctl 18` and the code's six digits as hex). With both lines on Verizon, 310260 on the first stack was answered error 0 after 8 s and that stack moved to channel 66686 (T-Mobile), the second stack's call on Verizon untouched: two carriers at once, one of them ours to name.
- Not done: the scan (G#0734) and its results, so nothing yet measures the carriers before the choice.
