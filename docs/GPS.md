# GPS on husky

The receiver is a **Broadcom BCM4776** (dual band, L1 + L5; the bugreport's "GNSS Hardware Model Name: Broadcom, BCM4776", the patch's `AsicVersion=0x004776A0`), on its own SPI port to the AP. No TEE, no modem and no AoC are needed on this path. Sources: google-modules/gps/broadcom/bcm47765 (`bcm_gps_spi.c`, `bcm_gps_regs.c`, `bbd.h`), zuma-board-gps.dtsi (husky includes it through zuma-shusky-board.dtsi), the factory vendor image, the 2026-08 bugreport.

## Wiring

| Line | Pin | Bank | Direction |
|---|---|---|---|
| HOST_REQ (the chip has data) | gpa5-3 | FAR_ALIVE G#154E_0000 | in (EINT53, level high) |
| MCU_REQ (the AP wants the chip awake) | gpp4-3 | PERIC0 G#1084_0080 | out |
| MCU_RESP (the chip is awake) | gph3-2 | HSI2 G#1304_0000 | in, pull-down |
| nSTANDBY (its only power/reset line; high = run) | gph3-3 | HSI2 G#1304_0000 | out |
| PPS (optional) | gpp14-1 | PERIC0 | in |

SPI: spi_21 = HSI0 USI3 at G#111E_0000, mode 3, feedback delay 1, at most 26 MHz, the controller's own chip select (fixed-function pads; Linux uses PDMA above 64 bytes). Clock path: CMU_HSI0 mux +G#1020, divider +G#1820, gates +G#2124 / +G#2104 / +G#2108 / +G#20D0, Q-channel +G#30D0; USI mode SYSREG_HSI0 + G#1020 = 2 (ferros `spi::GPS`).

Rails on the sub PMIC (enable bit 7, voltage bits 5:0): L9S_GNSS_CORE G#37 (725 mV + 12.5 mV/step), L10S_GNSS_RF G#38 and L11S_GNSS_AUX G#39 (700 mV + 25 mV/step). ABL leaves them **programmed but off** (1.20 V, 1.80 V, 1.80 V), as it does the sensor rails.

## Measured under ferros (2026-10-24 night)

`diag gps up`: the three rails on, the lines set, nSTANDBY high, 250 ms: **MCU_RESP answers at once** (the chip's wake handshake), and the SPI framing answers: every reply starts with status G#19 (no error, 16 KB free in the chip's receive ring by the driver's encoding). The indirect register read (`[G#80, G#24, 5, address LE, G#02]` then `[G#A0, 0 × 11]`) echoes the address one byte later than the driver's comments say (`08 90 40 10 40` for G#4010_4090), so the value field is at bytes 6–9; the first read after power-up only primes the channel. HOST_REQ stays low: the ROM waits for the host.

## The protocol above (from the driver and lhd)

- **SSI framing** (kernel): full duplex; control byte G#50; header `[G#50, len lo, len hi]`; receive = send `[G#50,0,0]`, get `[status, len lo, len hi]`, then clock len+3 more; the status byte's bits 2:0 × {32, 256, 2048, 16384}[bits 4:3] is the chip's free receive space (never send more), bit 6 an error.
- **Wake**: MCU_REQ high, MCU_RESP within 100 polls of 1–2 ms (re-pulse every 20), transfer while HOST_REQ is high or there is data to send, MCU_REQ low.
- **Firmware**: ROM plus a RAM patch loaded every boot, /vendor/firmware/SensorHub.patch (336212 bytes of ASCII hex; blob 164413 bytes, a Cortex-M patch with an on-chip position engine and NMEA generator). lhd's download states: AUTOBAUD → SYNC → VERSION_INIT → REQUEST_DOWNLOAD → DOWNLOAD_START/COMPLETE → VERSION_CONFIRM → "Patch loaded and verified" → transport synchronised. The transport above SSI is Broadcom's proprietary "TransportLayer" (reliable packets, sequence numbers) carrying RPC; not NMEA. lhd also reads the die's lot/wafer position: identity data, never logged or committed.
- **Getting a position**, cheapest first: the on-chip engine (`$pglirm,req_breadcrumb,pvtOnChip,periodSec,%d,...` in lhd, gpsd and the patch); else gpsd's session replayed and its measurements decoded (ferros's own position engine); else CHPP through the AoC's CHRE (the chip has a UART to the AoC).

## Captured and decoded (2026-10-25)

Captures on rooted Android with `tools/gtrace` (a freestanding ptrace tracer, built for aarch64 Android without libc or the NDK): lhd started under it with the system's lhd and gpsd stopped, every read and write on `/dev/ttyBCM`, `/dev/bbd_control` and the nSTANDBY sysfs file logged with its bytes. Captures, the patch and lhd/gpsd binaries stay on Harbor (/mnt/Harbor/tmp/gps-capture-2026-10-25): they are Google's and this phone's.

- **What lhd does:** nSTANDBY `0`, read back, `1`; `BBD:PassThru=1` to `/dev/bbd_control` (the kernel's bridge driver then passes bytes straight through); bursts of G#80 (autobaud); then Broadcom's packet transport on `/dev/ttyBCM`. The kernel driver adds only the SSI framing below.
- **SSI (bcm_gps_spi.c, SSI_MODE 1, SSI_LEN 2):** full duplex, control byte G#50; out `[G#50, len lo, len hi, data]`, in the same clocks `[status, its len lo, hi, its data]`; a read is a three-byte probe then a transfer of that length; MCU_REQ/MCU_RESP wake around it, HOST_REQ says the chip has data.
- **The packet transport (from lhd's builder, G#42368):** `b0 00` opens, `b0 01` closes; G#B0, G#11, G#13 inside are escaped as `b0 03`, `b0 04`, `b0 05`. A frame: sequence (host and chip each count their own), length low, flags, then one byte per set flag bit in bit order (G#02 the reliability/channel byte on host packets, G#40 the length's high byte, G#80 the flags' high byte, G#100/G#200 zero bytes on the sync packets), the payload, then **CRC-8 (polynomial G#4D, MSB first, initial 0) over everything after the sequence byte, nibbles swapped**. Verified on all 50,244 frames of the first capture. Host packets with flag G#02 are acked by the chip (flags G#05 or G#25, no payload, the acknowledged sequence first); the chip's own packets are never acked by the host. Sessions open with sync packets (host flags G#380, chip G#180).
- **Above it:** host RPCs start G#1E, chip messages G#1F, then an id and a length, wrapping an inner `c0 c1 … c0 c4` frame. The patch goes as 239 messages `05 83 96 …` with an address and a 912-byte chunk each; a second stage as `1e 83`.
- **The position on Android is gpsd's**, computed on the host from the chip's measurements: no NMEA and no plain position travel over this transport (the chip's ~20 KB/s after the fix carries measurements). The patch has an on-chip engine and NMEA generator (`ONCHIP_NMEA`, `$PGLOR`) and formats `$pglirm,req_breadcrumb,pvtOnChip,…` itself; gpsd only parses that string (G#31E7C4, from message type 11 of its dispatcher) and starts an on-chip batching session from it — the request seems to come from the AoC side (the chip's UART to it), and the on-chip fixes go back there. Writing the string into gpsd's `glgpsctrl` pipe did nothing.

**Under ferros (`diag gps boot`):** the chip powered from cold, the transport synced and the patch downloaded by ferros itself — lhd's opening replayed from the vault (`gps.replay`, records cut from the capture; Google's patch is in it, so vault and Harbor only): 554 records in 3.3 s, every reliable packet acked, no CRC failures, and the chip's opening messages byte-identical to what it sent lhd, then its periodic `1F80` reports.

**Navigating under ferros:** the first 60 s of lhd's session replayed in real time (each record waits for its acks and lhd's own gap): 987 records, all 980 reliable packets acked, 9,163 frames from the chip with no CRC failure, and in the ten seconds after, **18.1 KB/s from the chip** — the rate it streamed measurements to gpsd on Android once tracking — its messages now mostly `1F80` with `1F81`. The configuration and aiding in that session are stale (the capture's time and position); the chip navigates regardless.

## The on-chip engine: a fix under ferros (2026-10-25 night)

**How gpsd turns it on:** gpsd's config has `IgnoreOnChipRequest` (a `hal` attribute; with it true the `$pglirm,req_breadcrumb,pvtOnChip,…` request on `glgpsctrl` is dropped, which is why it did nothing before). With it false (a copy of gps.xml bind-mounted over /vendor's, `Log="LOGCAT"` and `LogPriMask="LOG_DEBUG"` for gpsd's own log) and no other location client active, `$pglirm,req_breadcrumb,pvtOnChip,periodSec,1,batchOption,2` makes gpsd switch "from on-host ME to on-chip ME": it restarts the chip, sends its configuration, LTO orbits, ephemerides from its store, the time (`87 81`) and its last position with the time (`d0 81`), then a breadcrumb request. `batchOption` 2 is `GL_BATCH_OPT_MASK_ON_LOCATION_FIX` (each fix reported, period 1 s); with 0 the chip batches silently. Then gpsd sends nothing more: the chip navigates alone and sends a fix a second.

**The fix message:** chip payload `1f 80 …`, inner frame `c0 c1 … c0 c4` (G#C0 inside escaped as `c0 c0`; inner header: class `01 81`, length u16, checksum u16 = the 16-bit sum of class, length and body bytes without the 2-byte trailer, then the body), body id byte G#16 (the tenth byte from the class). gpsd's decoder (the `BlobStatus V:%c Lms:%u Lat:…` log, its bit reader at G#49C6F0) reads the message as **little-endian 32-bit words, most significant bit first**; from the class's first bit: error estimate u10 m at bit 221, the chip's ms clock u32 at 231, latitude s32 at 311 and longitude s32 at 343 in 2⁻²³ degrees, altitude s16 m at 375, speed s16 /64 m/s at 407, track s16 /64 ° at 439. Checked against gpsd's own decode of all 213 fixes in the capture.

**Under ferros:** `diag gps boot [s]` (now the driver process, below) replays that session (the vault's `gps.replay`: 533 host records, 18 s; the patch, LTO and this place's last position are in it, so vault and Harbor only), with the two time messages rewritten from the RTC (GPS time = UTC + 18 s; the checksum adjusted by the bytes' difference, the packet CRC redone; a time of week whose bytes would need the C0 escape moves on a millisecond). Result: **the first fix 11.2 s after power-up, 84 fixes in 90 s, settling at ±8 m**. The session stays up after the diag: the service loop reads the chip when HOST_REQ rises (`gps::poll`), `diag gps fix` shows the count and the latest, `diag gps off` drops it (nSTANDBY low, the rails off). The chip draws about 39 mA tracking (its own `$PGLOR,…,PWR` report under Android).

**Agreement:** the same engine under Android gave the same place (its fixes under gpsd's log, the same spot to a few metres); both sit about 150 m north and 40 m east of the fix Android's host engine (gpsd with Maps) reported indoors an hour earlier. Which of the two engines is right indoors is open; an outdoor fix with both settles it.

## From the sky, on ferros's own aiding (2026-10-26)

What gpsd sends after the patch download, from the on-chip capture (lhd4): the chip's second firmware stage (`02 80` writes with ~1 KB code chunks, ~58 KB), configuration (`03 00`, `06 00`, `10 00`, `17 00` strings), then the aiding — `87 81` time, `d0 81` position and time (sent three times), `8e 81` ×3, `83 81`, `92 81` (not identified), and the LTO subset as `82 81` messages (`1e83` + continuations, ~10 KB). In on-chip mode gpsd uploads no ephemerides ("GenerateAiding() skip because it's onchip ME").

- **Cutting messages out of a replay:** the transport sequence is not under the CRC, so a frame after a cut gets its sequence moved back by the frames cut; every RPC carries a trailer counter (+1 per message, restarting with the second stage), moved back the same way. A rebuild that cuts nothing is byte-identical to the capture.
- **Without the LTO** (`gps.replay.sky`, 517 records): first fix 166 s once, nothing in 300 s once (indoors); the chip decodes its own orbits.
- **`d0 81` is needed:** cut, or with its position zeroed, the chip stays silent for 5-8 minutes (a zero position with whatever uncertainty the message carries points it at the wrong sky). Decoded so far: latitude u32 in 2⁻¹⁶ degrees at body offset 2 (10 bytes after `c0 c1`), longitude u32 in 2⁻¹⁵ degrees, west positive, at body offset 14; the rest (likely altitude and uncertainties) not yet.
- **ferros's own position:** every session's last fix goes into the vault (`gps.last`), and the next session's `d0 81` carries it (gps.rs `patch_aiding`). **With no LTO, ferros's last fix and the RTC's time: first fix at 92 s, 393 fixes in 8 minutes, ±6 m** (`diag gps boot 480 sky`). What remains from the capture is Broadcom's firmware and gpsd's configuration, not data about the sky.
- The replay with the LTO kept (`gps.replay`) slowed as its aiding aged: 11-18 s on 2026-10-25, 78 s and once nothing in 90 s the next morning.
- Open: the three unidentified messages; the uncertainty field is narrowed to one of two (below, "The position aiding, d0 81", 2026-11-11), and a start with no last fix now carries the zone's place ("A rough start from the zone").

## The driver is a process (2026-10-26)

`payloads/gps` runs the chip from EL0 (`tools/husky-gps.sh [sky]`): the SPI port and the four lines thru MMIO grants (`usi3-spi`, `gpio-far-alive`, `gpio-gpp0`, `gpio-hsi2`), HOST_REQ as its own interrupt (`gps-host-req`, EINT53 = SPI 63, level high), the replay and the last fix thru the vault scope `gps.` (values larger than a transfer read piecewise: `store_get_at`, the kernel keeping the value between reads), and the power thru a new kind of capability: `--power gps`, `SYS_POWER`, the kernel's sequence for the rails (ACPM), the port's clocks and the pin modes, run only on the X3 so it cannot interleave with the service loop's own firmware calls. The `gps` endpoint answers FIX (33 bytes: valid, count, age, lat, lon, alt, error, speed, track) and STOP (power down, exit); `payloads/gpstest` is its test client. The kernel's gps.rs is down to the power switch (its `diag gps` tools gone, the last, `off`, on 2026-11-10: a driver that ends has its switch turned off by the kernel); the port runs thru `ferros_spi`, the crate the switch sets the port up with.

Measured: the replay in 7.9 s (533 records, every packet acked, no CRC failure), a fix decoded and served on the endpoint, STOP powering the chip down. The same afternoon neither the driver nor the kernel's own path (before it was removed) got fixes reliably from where the phone then was: one fix at 144 s and none after, then nothing in 4 minutes; the sky, not the driver, is the open question there.

## Aiding: Broadcom's LTO (measured 2026-10-26)

The replay carries gpsd's aiding from the capture night: the time (ferros rewrites it from the RTC), the last position, the ephemerides gpsd kept, and an LTO file — why the first fix takes ~11 s. LTO ("Long Term Orbits") is Broadcom's service, from Global Locate (hence glpals.com and gpsd's `Gl*` names): every satellite's orbit and clock predicted days ahead. gpsd keeps checking it against the broadcast ephemerides (`CompareLtoBEPos … deltaPos`, 145 lines in one night's log) and flags satellites where they disagree.

- **Where the Pixel gets it:** its `/data/vendor/gps/lto2.dat` is byte-for-byte `http://gllto2.glpals.com/7day/v5/latest/lto2.dat` (~188 KB), fetched daily (gps.xml `HttpSyncLto`, `LtoSyncThresholdDays=1`; `ltoStatus.txt` = unix time of the last fetch). The server regenerates it a few times a day.
- **Open:** plain HTTP and HTTPS both answer; no key, account, signature or terms shown anywhere. Variants on the same path: `7day/v2` 59 KB, `v3` 103 KB, `v4` 146 KB, `v5` 188 KB, `4day/v5` 123 KB (gpsd's compiled-in URL is the 4day one). Also `http://gllto.glpals.com/rtistatus5.dat` (240 bytes, real-time satellite health); gpsd's `rto.dat` URL answers 404.
- **The file:** magic `ff ca de 00`, u32 length (file − 8), u32 1, 16 bytes that change per file (likely the "LTO file id" gpsd logs and sends with its upload), u32 G#75A0DE5 and u32 5292 (the header's end) in every variant, u32 70, then 70 × (index, offset) into G#44-byte records, then the bulk. gpsd logs "LTO under license to 'google', license #69" on reading one: the feed is made for Google's licence; the bytes are served to anyone.
- **Our stance:** published openly, unposted and unauthenticated, exactly as the Pixel fetches it; ferros fetches it the same way for its own chip. If Broadcom or Google ask, it comes down.
- **Not done yet:** a fresh file into the chip. gpsd's upload is the `1e83`/`1e82` messages; one capture on Android with the exact file it uploads shows the layout, then ferros builds them from a file it fetched (desktop over USB/Photon, or WiFi). Alongside, not instead: the chip's own learned ephemerides kept in the vault, and public broadcast ephemerides (IGS/NASA), so one company's feed is never the only path.

## Location is the person's (owner, 2026-11-04)

- **No GPS while nobody has attested.** The one exception is locate (AUTH.md "Locate", a plan).
- **On demand (owner, 2026-11-10: "Wire it so GPS stays green but no visuals for satellites since we're not rx'ing and all that until something like mahere calls it or I open the GPS screen (which should turn it on whilist GPS screen is open) or Photon a friend pings for my location").** The switch on means GPS is allowed, not that the chip receives. The driver runs only while a process holds a claim (`SYS_CLAIM` 37, kernel process.rs `CLAIMS`, ferros_sys `claim`):
  - Op 0 claims a right (only `gps` today), proved by Settings (the map's GPS page, while it shows with the screen on) or by the `gps` endpoint's send right (a kist the person granted GPS). Refused while nobody is present or GPS is switched off. Op 1 releases it. A process's end, any way, drops its claims (`end_process` and `kill_locked`).
  - The service loop starts the driver as the claims go from none to one and kills it (chip powered down) as they go back to none, woken by the change (`sev`), never a timer. A driver that ends by itself while claimed is not started again until the claims go to none and back. Switching GPS off, or nobody present, drops every claim.
  - Op 2 lists who claims a right (a kist by its capsule address, a system process with zeros), for Settings: the GPS and permissions pages say "using now". Fact 85 carries the count and a change count.
  - Op 3 asks the driver FIX or SATS for a Settings holder that holds a claim, as its own CALL_LIVE call (the map has no slot left on init's grants page for a `use gps` of its own). The position passes thru; the kernel keeps none of it.
  - Doorbells, no polling (owner, 2026-11-10: "Needs a doorbell on the driver's fix counter, for sure. 1s poll can desync too"): the driver's op 3 WATCH (`count u32` → the count now) is held until its fixes or fix messages move; the map's GPS page holds one thru the kernel (op 3 with x1 = 3 | count << 8, not CALL_LIVE, so a driver not started yet takes it when it first receives) on a thread of its own, and reads FIX when it rings. Op 4 registers a word in a Settings holder's arc that the kernel writes GPS's claims into at every change, waking its waiters: the permissions page's "using now".
  - The driver sleeps in one wait for HOST_REQ's interrupt and a call to `gps`: an interrupt wait with no deadline, the kernel waking the endpoint's poller out of it for a call (and returning at once when one was queued before the wait). It looked at its endpoint every 1/64 s before.
  - The coordinates follow the device's base (owner: "follow the base, yes"): decimal degrees at six arabic places, five hex or six dozenal; degrees, minutes and seconds each in the base, seconds to one digit after its point.
  - A kist claims, then calls its `gps` slot with `call_live` (ERR while the driver is still replaying its session), and releases or simply ends.
  - The console's GPS circle is lit while GPS is allowed and a person is present; its satellite rings and numbers only while the driver runs. A driver's measures and tracks are emptied as it ends, so a stopped driver's satellites are not drawn.
  - The GPS page shows the seven Dymaxion words (vsf WorldCoord), degrees with their fraction and degrees, minutes and seconds once there is a fix, on the screen only.
- **The last fix is the person's.** `gps.last` is identity class (kvault.rs `IDENTITY`): while locked the driver can neither read nor write it.
  - The old device-class entry was deleted the same night.
- **The replays keep no place.** They held the capture's position (three `d0 81` messages each, the place they were captured), and they are device class.
  - The driver's scrub mode (input G#02) zeroes those positions through `patch_aiding`, so the checksum and CRC are redone, and writes the replays back in pieces. It never powers the chip.
  - Run once on 2026-11-04. Verified on the stored bytes: no latitude or longitude left in either replay.
  - The messages themselves stay: cut or zeroed, the chip waits 5-8 minutes alike, and zeroed keeps the record sequence the chip acknowledges.
  - The driver says where the aid's place came from: "position from the last fix", "from the zone in effect, <zone>" (2026-11-11), or "from none".
- **Not checked:** the replays' `92 81` and `8e 81` messages are not decoded, so I can't rule out that they also carry a place. The capture's own files stay on Harbor.
- **Passive reads and the hourly fix** (proposed 2026-11-11, LOCATION.md): a `place` right that reads the last place without turning the radio on, a place service that keeps it from every fix and the serving cell, and at most one fix an hour of its own, screen on. Nothing the chip learns survives a session today (its rails go off with the driver, its firmware is reloaded each start): LOCATION.md "GPS: what a fix costs".
- **A first fix with no last position starts cold** (about 5-8 minutes, measured with a zeroed position); since 2026-11-11 it starts from the zone in effect's principal place when there is one ("A rough start from the zone"). Every fix after it, in that person's session, starts from their own last fix.

## The satellites (2026-11-07)

The fix message also carries every signal the chip tracks, one 56-bit record each at its end.
Decoded against gpsd's own output for all 213 fixes of the on-chip capture (lhd4.trace with logcat3.txt: `$GPGSV`/`$GLGSV`, `$GNGSA`, `$PGLOR,SAT`), with a scratch Rust decoder that includes the driver's own `payloads/gps/src/sky.rs`.

Where the records are, bit numbers as in "The fix message" (little-endian 32-bit words, MSB first, from the class's first bit):
- They start at bit 585, or 617 when bit 213 (the track flag) is set: the track brings a 32-bit block (the track s16 at 439 and 16 bits more), and everything after it moves.
  Bit 213 is the only flag in bits 200-220 that varied in the capture (167 of 213 set).
- The count is a u7 17 bits before the first record (bit 568 or 600).
- The message ends 16 bits after its body, and the body is the records' end less one bit rounded up to a whole 32-bit word: `len × 8 = ⌈(start + 56 n − 1) / 32⌉ × 32 + 16`, true of all 213.
  The driver checks it before reading a record; a message that fails is counted (`fix messages laid out otherwise` in its 32 s report) and gives no satellites.
- There is no other per-satellite message in on-chip mode: besides the fix (G#16) the chip sends only a 14-byte `01 81` id 08, a 122-byte class 04 message, and 22-byte class 03 messages, none of which grows with the satellites.

One record, its bits in order:

| Bits | Field | Values seen |
|---|---|---|
| 0-5 | PRN u6 | GPS PRN; GLONASS the orbital slot (NMEA 64 + slot, `$PGLOR,SAT` `R` + slot) |
| 6 | used | `$PGLOR,SAT` flag G#02 |
| 7 | always 1 | |
| 8 | unnamed flag | `$PGLOR,SAT` flag G#20; clear on the strongest satellites in the fix |
| 9 | always 1 | |
| 10-15 | system u6 | 0 GPS, 8 GLONASS |
| 16-23 | elevation s8, degrees | 5 to 75 |
| 24-39 | azimuth u16, degrees | 0 to 360 (360 is north as well) |
| 40-47 | band u8 | 0 L1 (GLONASS G1), 2 L5 |
| 48-55 | C/N0 u8 | gpsd's dB-Hz = ⌊(raw + 16) / 4⌋ |

**Match:** 3032 records in the 213 messages, each one found as a row of gpsd's GSV (3032 rows): elevation, azimuth and C/N0 3032 of 3032; the count against gpsd's distinct satellites 213 of 213 fixes; C/N0 and both flags against `$PGLOR,SAT` 2857 of 2857 L1 records.
The used bit against `$GNGSA` agrees on 2844 of 2857 L1 records: the 13 others are `$PGLOR,SAT` flag G#33, which gpsd leaves out of GSA (it lists G#3F, G#3B and G#1F), and nothing in the record tells G#33 from G#3F; the satellites-in-fix count then matches gpsd's on 203 of 213 fixes.
L5 records carry no used bit of their own (always clear), and gpsd's GSV gives them no elevation or azimuth; the chip's are the same as the satellite's L1 record (166 of the 175 L5 records had one, all 166 the same).
The C/N0 offset is fixed only to gpsd's integer: ⌊(raw + 16) / 4⌋, round((raw + 14) / 4) and ⌈(raw + 13) / 4⌉ are the same function, so the true value is (raw + 13 to 16) / 4; the driver keeps raw + 16 in quarter dB-Hz.
Not seen in the capture, so not known: Galileo, BeiDou and QZSS system codes, L1C/E1/E5a/B1/B2a band codes, and a GLONASS frequency channel (it is not in the record).

**No Doppler.**
The record is fully accounted for above: no Doppler, range rate or pseudorange in it, and no other message carries them in on-chip mode (in host mode the chip streams measurements at ~18 KB/s, which would have them, but then the position is ours to compute).
A satellite's line-of-sight velocity therefore needs its orbit (the ephemeris or LTO), not the chip's report; its motion across the sky comes from successive elevations and azimuths.
Those are whole degrees, and satellites cross the sky at about half a degree a minute: in the capture's 2908 pairs of successive fixes the elevation changed 18 times and the azimuth 15, never by more than one degree.
So the driver keeps both: the plain change since the previous fix that had the signal (mostly 0), and the rate between the first and the latest one-degree step seen on each axis, in millidegrees a second (the capture's 3.5 minutes gave 7 to 9 mdeg/s where two steps were seen, about 0.5° a minute).

**In the driver** (`payloads/gps/src/sky.rs`): a fixed table of 64 signals, two of them swapped at each message, a signal found in the previous one by (system, band, PRN).
Op 2 SATS on the `gps` endpoint serves the latest list (layout in main.rs's header: 25 bytes a signal), and the measure slots carry SATS_SEEN (a satellite on L1 and L5 counts once), SATS_USED and CN0 (the best, milli-dB-Hz) beside the state and the error estimate.
`gpstest 02` prints the list.
Satellites come only with fix messages: while the chip searches before its first fix there is no list (next section).

## What the chip sends before a fix (2026-11-11)

Owner, 2026-11-11, the Pro's GPS page showing zero satellites for hours: "can't we figure that out from the orbital data anyway? Like there's zero satellites showing on this page is the thing" ... "Please. I'd like to see what's actually going on in this thing."
The driver's 32 s report then said about 2,900 frames per 32 s (90 a second), some 2 KB/s, 0 fix messages: some 22 bytes a frame on the wire, none decoded.

**The capture has no message from the chip before an on-chip fix.**
Every CRC-good frame of the captures, counted by its kind (flags, the second flags byte, the payload's first two bytes, the inner frame's class; the scratch decoder that found the satellites):

| Capture, stretch | Kinds (count, bytes a frame deframed) |
|---|---|
| lhd4 (on-chip), the configuration's end (406.2 s) to the first fix (415.2 s) | acks `05` ×5 (6 B): nothing else |
| lhd4, 32 s after the fix (450-482 s) | `1f80/0181` ×64 (108 B: the fix G#16 and the 14-byte id 08, one each a second), `1f80/0381` ×32 (35 B), `1f80/0481` ×32 (135 B) |
| lhd3 (gpsd's own engine on the chip's measurements, 60-92 s) | `1f80/0280` ×5403 (114 B), `1f80/0481` ×814 (135 B), acks ×231, flags G#40 `1f80`/`1f81` `0280` ×258 (some 265 B) |

- In on-chip mode the chip says nothing between the end of its configuration and its first fix (9 s in lhd4); after it, the four messages a second above, satellites only inside the fix.
- `02 80` is the measurement stream gpsd's own engine reads (its log's `GlPe_MeIfImpl::ChipData`): 100 to 200 messages a second, 10 to 25 KB/s, a byte stream split across messages (a length u16 after the checksum, then the stream, G#E0 marking records of its own). It carries the per-satellite measurements gpsd turns into a position, so it is the place tracking state would be; it is not decoded, and it comes only in host mode, which the driver's replay is not.
- The Pro's 90 frames a second at 22 bytes match neither: no layout for satellites before a fix can be decided from the capture.

**So the driver counts what comes, by kind, on the device** (payloads/gps `tally`, op 4 FRAMES):
- Every CRC-good frame is counted by its kind (key `[flags, second flags byte or 0, the payload's first two bytes, the inner class]`, 16 kinds at most, more counted as "past the table"), with its bytes and when the latest came; the latest two frames of each kind are kept (256 bytes each), never a fix message (its position is the person's).
- The 32 s report has a second line: `gps: frames by kind, the last 32 s: 05/0000/0000 x5 (6 B) 00/1f80/0381 x32 (35 B) …` (flags, `.`second flags byte, `/` the RPC, `/` the class, the count since the last report, the mean bytes deframed). It says what the chip sends without a byte of what it says.
- `gpstest 04` lists the kinds with their counts; `gpstest 04<k>` (`0402`: kind 2) prints kind k's latest two frames in hex, 32 bytes a line. Those bytes are the chip's: a kind other than the fix could echo the aiding's place, so a capture of them stays on Harbor.
- Reading a kind: `80.01/0101/0000` is the chip's sync packet (it restarted its transport and waits for the host's); `05/0000/0000` an ack; `00/1f80/0280` the measurement stream (the chip working as gpsd's measurement engine); `00/1f80/0381` and `0481` its per-second companions of the fix.
- FIX's reply carries the frame count and the kinds after the fix (bytes 33-37), and WATCH's change count moves every 64 frames, so the map's GPS page says, before a fix, how many messages of how many kinds have come (ferros_lang `Say::ChipHeard`), moving as the chip talks. The console's GPS circle says "searching" (the driver's STATE 1) instead of "no satellites"; it has no rings to draw until the first fix brings satellites.

The owner's other thought, the sky from the orbits: the satellites above a place at a time follow from an almanac or the LTO file and a rough position, with no word from the chip. ferros has no almanac of its own yet (the replay's LTO is the capture's, past its 7 days); a predicted sky would say which satellites should be up, not which the chip hears, so it would sit beside this, not replace it.

## The position aiding, d0 81 (2026-11-11)

Decided from the two sessions that sent it: lhd4 (three identical messages at 406.1-407.0 s) and lhd2 (three at 1478.7-1479.7 s), 82 bytes from the class, byte offsets from the class, little-endian (no place written here: the position words are masked in what was read):

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | class `d0 81` |
| 2 | 2 | length, 80 (the bytes after it) |
| 4 | 2 | checksum (`87 81`'s rule) |
| 6 | 2 | 0 in both |
| 8 | 4 + 4 | latitude, 32.32 fixed: the high word in 2⁻¹⁶ degrees (what the driver writes), then its fraction word |
| 16 | 4 | 6 in both |
| 20 | 4 + 4 | longitude, 32.32, the high word in 2⁻¹⁵ degrees west positive, then its fraction |
| 28 | 4 | 7 in both |
| 32 | 4 + 4 | a 32.32 value, a few tens (of metres, if metres) in each, the two sessions eight apart |
| 40 | 4 | 8 in lhd4, 7 in lhd2 |
| 44 | 4 + 4 | a 32.32 value, a few tens in each, the two thirteen apart |
| 52 | 4 | 13 in lhd4, 10 in lhd2 |
| 56 | 2 + 2 | GPS week, then 0 |
| 60 | 4 | time of week, ms |
| 64 | 4 | 0 |
| 68 | 2 | 436 in lhd4, 455 in lhd2 |
| 70 | 2 | 98 in both |
| 72 | 8 | 0 |
| 80 | 2 | the RPC trailer counter |

- The fraction words are why the driver writing the high words alone works: they are under 2⁻¹⁶ degrees, two metres at most.
- **The uncertainty field is not decided.** The two values at +32 and +44 are an altitude and an uncertainty by their size and their pattern (each a 32.32 followed by a small integer, like the position's), but which is which the capture cannot say: gpsd logs its aiding position with `HorzUnc` and `VertUnc` (`GlPeAsstPosMgr: New position`) only in host mode, which never sends `d0 81`, and the two sessions that did have no plain log of it (lhd4's gpsd writes it in its encoded form, `~^~{…}`; lhd2 has no log). The small integers (6, 7, 7 or 8, 10 or 13) and the u16 at +68 are not known either.
- The candidate for the horizontal uncertainty is +44 (its high word whole metres): a few minutes after a session of fixes, tens of metres is what gpsd's propagation gives. The driver writes it only when asked (input bit 2, `Aid::unc`): the test is one start with the zone's place and the candidate set against one without, from the same place. A first fix much sooner with it set says +44 is the uncertainty; a chip that never fixes says it is the altitude.

## A rough start from the zone (2026-11-11)

With no last fix of the person's (`gps.last`), the `d0 81` aiding carries the zone in effect's principal place instead of the zeroed one: the zones document's city for that zone (zone1970.tab's, TIME.md "The zones document"), from the kernel (SYS_ZONE op 7, the GPS driver only, ferros_sys `zone::place`, arc-seconds to 2⁻²³ degrees in the driver).
- Never a precise place: a city anyone can read in tzdata, which says only which part of the Earth the device is in. The console line says which source was used and the zone's name, never the numbers: `gps: position from the zone in effect, <zone id> (its principal place)`. No zone in effect (a fixed offset), or no zones document: the zeroed place, as before (`position from none`).
- A zone's principal place can be 2000 km from the person (the Pacific zone from Los Angeles reaches Seattle at 1550 km), about 18° of the Earth's arc: the chip still looks at the right half of the sky, where the zeroed place (the Gulf of Guinea) is the wrong one for most of the world.
- The uncertainty stays the replay's (above) unless the driver is asked to write the candidate: `ZONE_UNC_M` = 1 << 21 m (some 2100 km), covering nearly every zone from its principal place.
- The zone follows the device's choice: found by the cellular network (NITZ and the MCC's country, before any fix) or by an earlier position, or set by hand.

## No fix, 2026-11-18: the replays lost their aiding

Owner, 2026-11-18: "GPS. what's the deal there? ... right now I get nothing. it did work sporatically before."
Measured on the Pro (boot b976, indoors, night), the driver started by the GPS puck's claim, then twice more by hand.

**What the chip did.** `gpstest 04` (the driver's frames by kind) and its 32 s reports, three starts:

| Start | Replay | What came | Then |
|---|---|---|---|
| the puck's claim, 19:57 | `gps.replay` (the kernel's restart gives no input) | 3455 frames in ~95 s: `02 80` ×1768 and its large forms (the measurement stream), `04 81` ×997, `a3 81` ×2, no `01 81` | silent: no HOST_REQ for 23 minutes, the driver asleep in its interrupt wait |
| `diag "restart gps"`, 20:24 | `gps.replay` | the same: HOST_REQ 2551, 3240, 3139 times in three 32 s reports, 4900 frames, 0 fix messages | silent again ~110 s after power-up |
| `kill gps`, then the driver spawned with input 01, 20:33 | `gps.replay.sky` | 812 frames, nearly all during the replay; `a0 81` ×5 (the chip's time: GPS week 2445 and a time of week matching the clock: it took the `87 81`) | silent for the 9 minutes watched, no fix (then, about 20:44, the Pro left ferros for Android; the test had only killed and spawned processes, so most likely another session's doing, not checked) |

So the screens showed nothing because there was nothing: no fix message ever came, so no satellites (they ride only in the fix message) and no position. The driver ran and answered; its 32 s report stops when the chip stops, because the loop only wakes for HOST_REQ or a call.

**Why: the replays in the vault are not the ones this document describes.** `tools/gps-replay-scan` (a host tool: every message a replay sends, by RPC and inner class, no payload bytes) on the vault export of that morning (/mnt/Harbor/Android/husky/vault-export-2026-11-18, taken before the fresh start and restored after it, so the vault held them before as well):
- `gps.replay`: 554 records, 9.2 s of lhd's gaps: the patch, the second stage, a host-mode session's start (`1e 81` carrying `8c 81` ×3, `83 81` ×2, `8f 81`, `92 81`, gpsd's periodic `1e 48`), cut off at 9.2 s. No `87 81` time, no `d0 81` place, no `82 81` LTO windows, no configuration strings `10 00`/`17 00`, no `09 00`. The on-chip session of 2026-10-25 had 533 records over 18 s with all of those. This is a host-mode session: the chip becomes gpsd's measurement engine (`02 80`), nobody answers as gpsd would, and it stops after ~100 s. The 554-record replay of lhd's opening (2026-10-25, "554 records in 3.3 s" above) is the likely source; how it came back is not known.
- `gps.replay.sky`: 509 records, 17.3 s: the on-chip session with its configuration and the `87 81` time, but no `d0 81` (the 517-record sky replay of 2026-10-26 had three, and `8e 81` ×3, `83 81`, `92 81`: by the count, those eight messages are gone, the sequences closed up over them). With no place the chip starts cold; above, a cut or zeroed place cost 5-8 minutes outdoors, and indoors at night it found nothing in 9.
- The driver's line "position from the zone in effect" was true of what it chose, but neither replay had a `d0 81` to carry it: the place never reached the chip. The driver now counts what the replay carried and says so after the replay (`gps: the replay carried <n> time (87 81), <n> place (d0 81) and <n> 09 00 messages`).
- The capture traces (lhd2, lhd3, lhd4) were on /mnt/Harbor/tmp, which has been cleared: the 533-record on-chip replay cannot be rebuilt from them.

"It did work sporadically before" fits: the replays with the place and the LTO gave fixes in late October (11-18 s, then 78 s as the LTO aged, 92 s with the last fix and no LTO); by 2026-11-11 the Pro sat for hours with no fix, the first sign of these replays.

Not explained yet: the kernel counted 3.3 million unmasks of `gps-host-req` in that boot before the first start went quiet, against some 2500 HOST_REQ passes the driver counts per 32 s; worth a look at the interrupt's level handling once the chip runs again.

## Proposed: a sky before the lock, and a faster lock (2026-11-18, for the owner)

### The birds before a lock

The sky above a place at a time follows from three things, none of them the chip:
- **Orbits.** CelesTrak's GP elements (`http://celestrak.org/NORAD/elements/gp.php?GROUP=gnss&FORMAT=tle`, 28 KB for every GNSS satellite; `GROUP=gps-ops` 5 KB) and its GPS almanac (`http://celestrak.org/GPS/almanac/Yuma/almanac.yuma.txt`, 19 KB, the current week's) both answer plain HTTP 200 (checked 2026-11-18), so ferros's own TCP reaches them. NAVCEN's YUMA/SEM did not answer plain HTTP (a timeout; HTTPS redirects). GP elements with SGP4 cover GPS, GLONASS, Galileo, BeiDou and QZSS in one form; a GPS almanac is the IS-GPS-200 Kepler equations, a few dozen lines. Either is good to a few km for a week, under 0.05° of sky.
- **Time.** ferros's clock: the satellites move about half a degree a minute, so a second of error is nothing.
- **A rough place.** Its error is what matters: moving the observer 100 km tilts the local horizon by 0.9° and shifts the parallax by up to 0.3°, so about 0.7° of sky per 100 km. A city-level place (10-50 km) is a few tenths of a degree; the zone's principal place (up to ~2000 km) up to ~15°, still the right birds in the right part of the sky except near the horizon.

About 30-45 satellites are above 5° at any time with the four constellations, inside the 64 tracks the driver publishes.

**Where the place comes from, best first, combined (the single egg rule):**
0. `gps.last`, the person's last fix (identity class, Eagle time stamped): metres, widening with its age.
1. A cell map the device learns itself: each fix stamps the serving cell (the modem's MCC, MNC, TAC and ECI) with the place, in the identity's vault; a later start in a known cell is good to the cell's size (a few km), and LTE's timing advance gives the distance to the tower in 78 m steps. No outside database, nothing asked of anyone.
2. fgtw.org's view of the request: the worker's `request.cf` carries a latitude and longitude at city level (workers-rs `Request::cf()`), so the reply to a call the device already makes (the signed exchange) can carry it, signed with the seed's key. Good to tens of km on a home WiFi; over LTE the address is the carrier's gateway, which can be far off (not measured yet).
3. The zone in effect's principal place (built, 2026-11-11): up to ~2000 km.
4. The MCC's country.

Each is a circle (a centre and a radius). The tightest circle is used only when every independent looser one agrees with it (its centre inside theirs, widened by both radii); a tight one that two looser ones contradict (an address behind a VPN in another country, say) is dropped and the console says which. The place is the person's: identity class like `gps.last`, never on a measure anyone reads, never in a log.

**Who computes it:** the GPS driver, while it runs (claimed), so the sky still shows only while GPS is in use. It reads `gps.almanac`, a VSF document of the elements (device class: orbits are public), refreshed at most daily (proposed: by the FGTW node from fgtw.org, which would fetch CelesTrak and NAVCEN over HTTPS and sign the document; not built, the owner keeping gnss data off fgtw.org on 2026-11-19) or by a plain HTTP fetch of CelesTrak's text with a fixed-column, checksummed parser in one place, as a second path. Each predicted bird is published as a track (`ferros_sys::Sat`) with C/N0 0 and not used: no new bit, a signal heard replaces its prediction by system and number.

**On the GPS rings** (`gps_rings`, the circle's satellites as bubble limbs meeting over the person): three looks, every one C∞.
- **Predicted** (from the orbits, not heard): the limb at a weight of 2⁻³, in the flavour moved toward white, and faded near the disc's centre by 1 − e^(−(r/r₀)²) (r₀ a quarter of the disc), so the meeting point over the person brightens only with real signal. Faint arcs pointing where each bird is.
- **Heard** (C/N0 from the chip, not in the fix): weight 1/(1 + e^(−(C/N0 − 28)/4)) / 2, about 0.06 at 20 dB-Hz and 0.48 at 40.
- **Used in the fix**: weight 1, the full 550 nm flavour, as built.

The GPS puck's sky plot the same way: predicted a hollow ring, heard a disc sized by C/N0, used the `USED` colour.

Pre-fix, in on-chip mode, the chip says nothing per satellite (above, "What the chip sends before a fix"), so before the first fix the circle can show predicted birds only. Heard-but-not-used before a fix needs the host-mode `02 80` measurement stream decoded; not proposed now.

### Aiding the chip so it locks faster

Known, enough to build: the SSI framing, the packet transport and its CRC, the RPC wrapper (`1e`, the inner frame's length + 2, the inner frame's length, 0; e.g. `1e 18 16 00` before the 22-byte time message), the inner frame (class, length, the 16-bit checksum, the trailer counter), `87 81` (week u16, time of week u32 ms, then 1000, likely the time's uncertainty in ms), `d0 81`'s layout (the table above, all but which of +32 and +44 is the uncertainty), and cutting messages from a replay with the sequences and trailer counters closed up (proven 2026-10-26).
- **Now:** the place is missing from both replays. The driver can put one back: build a `d0 81` from the table (the capture's small integers as they are listed, the place from the list above, +32 and +44 tested both ways) and insert it after the `87 81`, every later frame's sequence and trailer moved on by one, the inverse of the proven cut. With the person's last fix and no LTO this replay gave a first fix at 92 s (2026-10-26).
- **And the kernel should start the driver on the on-chip replay:** `gps.replay` as stored is a host-mode session (it can never give an on-chip fix); the restart passes no input, so it is what the puck and the map's page get. Either the restart passes input 01 (`gps.replay.sky`), or the store gets a corrected `gps.replay` (the owner's call; nothing was stored on 2026-11-18).
- **Not known, to reverse:** `8e 81`, `83 81`, `92 81`, `8c 81`, `8f 81`, and `82 81` (the LTO windows gpsd computes from `lto2.dat`). In on-chip mode gpsd uploads no ephemerides (its log: "GenerateAiding() skip because it's onchip ME"), so the on-chip engine's orbit aid is the LTO windows. Two ways in: a fresh capture on rooted Android with gpsd at LOG_DEBUG (its log names what it injects) beside the same day's broadcast ephemerides to correlate field by field, or gpsd's builders read from its disassembly. The capture also brings back a whole on-chip replay.

### Fresh aiding without Google's servers

- The LTO file is Broadcom's (glpals.com, Global Locate), licensed to Google; it still answers plain HTTP (`7day/v5/latest/lto2.dat`, 186 KB on 2026-11-18). Kept as the fallback only, and useless until `82 81` is decoded.
- Broadcast ephemerides, every constellation, from the IGS: BKG (`https://igs.bkg.bund.de/root_ftp/IGS/BRDC/<year>/<day>/`, `BRDC00WRD_S_…_01D_MN.rnx.gz`, the day so far, updated through the day) and ESA (`ftp://gssc.esa.int/gnss/data/daily/<year>/<day>/`, `brdc<day>0.<yy>n.gz` 58 KB for GPS, `.g` 83 KB for GLONASS, `BRDC00IGS_R_…_MN.rnx.gz` 1.2 MB for all). Neither answers plain HTTP and CDDIS wants an Earthdata login, so they are fetched and converted on fgtw.org or the host: RINEX to a VSF ephemeris document per day, signed, served to the device over plain HTTP. Two sources for one input. Into the chip once its ephemeris or LTO message is decoded; on the screen they are not needed (the almanac is plenty).

### What the owner would see

0. Today: the GPS circle lit and "searching", no rings; the puck's 0 and 0 and an empty sky plot; the map's GPS page counting the chip's messages, which stops ~100 s after GPS turns on, because the chip has gone quiet.
1. The driver started on the on-chip replay with a place put back: the same screens until the first fix, then rings and dots; about 1.5 minutes near a window (the 2026-10-26 figure), longer indoors.
2. The predicted sky: the moment GPS turns on, faint arcs for every bird above the horizon, before any lock and indoors too; heard birds brighten as the chip reports them, used birds go full. The point over the person stays dark until there is real signal.
3. Aided starts (the LTO windows or broadcast ephemerides decoded and injected, the place from the list above): first fixes in seconds to tens of seconds, and more of them indoors.

The 8a (Samsung KEPLER, booted through the modem's `gnss_boot`, data on SPI 21, BOARDS.md): out of scope here. It needs an Android capture of its HAL's traffic (akita-root has Magisk), its firmware path, then a driver of its own; the predicted sky above works there unchanged, since it needs no chip.

## Built 2026-11-18 night: the right replay, a place put back, the predicted birds

Branch gps-rough-fix. Measured on the Pro (b981, its flashed kernel, the driver hand-spawned, indoors at night).

**The right replay.** The driver takes no input as the on-chip replay (`gps.replay.sky`), as input bit 0 is; the kernel's start on a claim now passes 01 as well, so either side alone is enough. `gps.replay` (the host-mode session) is used only when asked by name (input byte with bit 0 clear).

**The reliable counter (found on the device).** The byte flag G#02 brings on a host frame is not lhd's ack of the chip: it is a counter, +1 for every reliable frame (0, 1, 2 … from the second stage's sync, every reliable frame of both replays). The chip acks a frame with flags G#25 (bit 0 the sequence, bit 2 the counter it took, bit 5 a byte not known) and refuses one whose counter is not the last plus one with flags G#29 (bit 3 in place of bit 2, the last counter it took beside it), and refuses every frame after it. Cutting messages closed up the sequences and the trailer counters but not this counter: `gps.replay.sky` jumps G#3D → G#43 (record 505, the `d0 81` and others cut) and G#43 → G#56 (record 506, the LTO windows cut on 2026-10-26), so **its last four messages (`03 00`, both `09 00`, `06 00`) were refused at every start**, the 2026-10-26 runs included. `tools/gps-replay-scan` now lists the jumps. The driver gives every reliable frame the next counter as it replays (`Renumber`): 5 renumbered, 0 not acked in time, against 5 refused (five G#29 replies in `gpstest 04`) in the first run, which renumbered nothing.

**The place put back.** After the replay's time message (`87 81`), when the replay carries no `d0 81`, the driver builds one (`place_record`: the table above, the capture's small integers, 32 at +32 and +44) as its own record, the time frame's sequence, counter and trailer plus one, then `patch_aiding` fills the place and the time as it does every replay's; every frame after it moves on by one (sequence, trailer, counter). The chip acked it. Which field is the uncertainty is still open: input bit 2 writes the place's radius at +44, bit 3 into the words after the latitude and the longitude (6 and 7 in the captures: plausible as metres after a session of fixes at ±6-8 m); neither was tried with a sky in view.

**The place's sources** (ferros_gnss::place, the single egg rule): each a circle; the tightest stands while each looser one overlaps it, and one that does not widens it to the smallest circle holding both, so no source silently wins. Today: the last fix (`gps.last`, its circle 2^6 m + 2^5 m/s of its age, 2^21 m with no time kept) and the zone's principal place (2^21 m). On the Pro there was no `gps.last`, so the zone alone: "position from the zone in effect's principal place (1 source …), the circle A#2097 km". fgtw.org's rough place is proposed below; the cell map (above) is not built.

**First fix: none in 9.5 minutes** (indoors, night, the zone's place 2000 km wide, no LTO), as on 2026-11-18 before; the chip took its time (`a0 81` ×5). The place and the counters were the two things known wrong; whether they shorten a start needs a run with the sky in view, and the uncertainty field decided (bits 2 and 3).

**The predicted birds** (payloads/gps predict.rs, ferros_gnss):
- The orbits: CelesTrak's GNSS GP elements (`http://celestrak.org/NORAD/elements/gp.php?GROUP=gnss&FORMAT=tle`) over plain HTTP thru `ip` (grant slot 9, `udp`, added to the kernel's list), read by a fixed-column parser with both lines' checksums, kept as `gps.orbits` (ferros_kept::gnss: a VSF document, `fetched` Eagle time, a column per element; device class), fetched again after 2^16 s. On the Pro: 143 satellites of the four systems, 0 refused, in some 0.4 s after the replay.
- The maths: the elements carried by SGP4's own secular rates (its Kozai undone, WGS-72, J2, J2², J4), TEME to the earth by the mean sidereal time, the place on WGS-84. Against the same day's GPS almanac (Yuma, IS-GPS-200's equations): every GPS satellite within 40 km and 0.1 degree of sky (src/tests.rs).
- Published as tracks after the heard signals: C/N0 0, not used (no new bit); a heard signal of the same system (or a code the chip names that is not known yet) within 4 degrees, or the same GPS or BeiDou number, stands for its bird. Worked out again every 2^6 s while they show (the wait's deadline: half a degree of a satellite's travel), from the fix once there is one. On the Pro: 51 birds the moment the orbits came (GPS 14, GLONASS 8, Galileo 12, BeiDou 17; `gpstest 05` reads the tracks as the display does).
- The console's GPS rings: used at full weight, heard by 1/(1 + e^(−(C/N0 − 28)/4)) / 2, predicted at 2^-3 as a second layer under the heard ones, in the flavour halfway to white, faded toward the centre by 1 − e^(−16 t²). Built and run on the Pro (the display restarted from a capsule of this branch: its console draws took 2.4 ms each against 1.6 ms before, the 51 rings the likely cost), not seen by eye: the capture showed the deck, not the corners. The stored display was put back after.
- The GPS puck's sky plot reads the same tracks: used a full dot, heard a dot sized and weighted by C/N0, predicted a hollow ring at an eighth, faded toward the zenith. Built and host-tested; not on a device.
- The tracks are readable by anyone (SYS_TRACKS), as the heard ones were: a sky in whole degrees says where the device is to some tens of km.

### Proposed for fgtw.org: a signed rough place

For the Photon session that owns fgtw-bootstrap; nothing here changes fgtw.org.

- **Request:** `POST http://fgtw.org/` (plain HTTP, as every seed call) with a VSF document holding one section `rough_place_ask`: `nonce` (`hb`, 32 bytes fresh from the device's entropy). No identity, no device key: the question is about the request's address, not the asker.
- **The worker:** dispatched by the section name as the others; reads `req.cf()` (workers-rs `Cf`): `coordinates()` (latitude and longitude, city level), `asn()`, `country()`. Keeps nothing, logs nothing.
- **Reply:** a VSF document signed with the seed's key (as its other signed replies), section `rough_place`:
  - `at` (`w`, the coordinates as vsf's WorldCoord), rounded to 2^-7 degree (under a kilometre: Cloudflare's own figure is a city's centre already);
  - `radius` (`u`, metres): 2^15 when Cloudflare gave a city, 2^19 when only a region, no section at all when it gave no coordinates;
  - `asn` (`u`), so the device can tell a carrier's gateway (often far off) from a home line;
  - `country` (`a`, the two ISO letters as Cloudflare gives them; a code, not a sentence);
  - `nonce` (`hb`, the request's, echoed: the reply answers this question and no replayed one);
  - the document's creation time (Eagle) is when it was answered.
- **The device:** checks the signature against the pinned seed key and the nonce, keeps the answer as `gps.rough` (identity class, beside `gps.last`: kvault.rs `IDENTITY` needs the prefix), and the driver adds it as a source circle. A carrier ASN widens it (2^19 m) unless the zone and the last fix agree with it. Over a VPN it lands in the wrong country, which the zone then contradicts and the combination widens to cover both.

## Android's aided session, captured (2026-11-19)

Owner, 2026-11-19: "both get a GPS lock indoors on Android."
So the Pro's BCM4776 locks indoors with what Android gives it, and ferros had to give it the same.

**How it was captured** (branch gps-indoor-lock, `tools/gps-capture`): the Pro in Android (`diag android`), Magisk root, gpsd's gps.xml bind-mounted with `Log="LOGCAT"` and `LogPriMask="LOG_DEBUG"` (and `IgnoreOnChipRequest="false"` for the on-chip runs), lhd stopped and started again under `tools/gtrace` (every read and write on `/dev/ttyBCM` and the nSTANDBY file, with its bytes), gpsd started after it, `logcat -b all -v monotonic` on the host.
Five sessions, every frame of each CRC-good: h1, h2, h3 host mode with the framework's normal aiding (Maps open), o2 and o3 on-chip from a cold chip with location switched off (no framework aiding, no other client), then `$pglirm,req_breadcrumb,pvtOnChip,periodSec,1,batchOption,2` into glgpsctrl.
Files (local only: Google's gpsd, lhd and patch, Broadcom's LTO, the place): /mnt/Harbor/Android/husky/captures/gps-2026-11-19/ with SHA256SUMS and B3SUMS; `gps-trace` (tools/gps-trace) reads them back.
gpsd's LOG_DEBUG log did not come this time (gpsd's own mount namespace saw the edited file; it logged only its `$PGLOR,0,RID` line), so the messages are named below by decoding them, not from its log.

**What Android injects** (the GNSS HAL's log, every session): the time (`Gnss::injectTime`, NTP, about every 5 s at a start), a place (`Gnss::injectLocation`, the network provider's, asked by the HAL "for 10000 millis"), PSDS type 2 (`injectPsdsData`, 48408 bytes, fetched by Play services: Google's predicted orbits) and a request for type 3, and SUPL (`agnssStatusCb type 1`: the SUPL connection, gps.xml `supl.google.com`).
gps.xml also has gpsd fetch Broadcom's LTO itself (`lto2.dat`, refreshed at the boot) and has it ignore the injected system time (`IgnoreInjectedSystemTime="true"`).

**Time to fix under Android** (gps provider's location elapsed time against the chip's power-up in the trace): 17.5 s (h2) and 10.5 s (h3, a few seconds after h2) in host mode; 42 s after a boot with Play services' aiding; on-chip from a cold chip with no framework aiding, 35.0 s (o2) and 48.7 s (o3), each 1.2 to 2 s after gpsd sent its LTO windows.

**What gpsd sends the chip:**

| Session | Messages host to chip (besides the patch, the second stage and the configuration) |
|---|---|
| host mode (h2) | `02 80` ×414 (gpsd's measurement-engine channel, up to 998 bytes), `8c 81` ×23 (418 bytes, about once a second), `83 81` ×2, `8f 81`, `92 81` ×2. No `87 81`, `d0 81` or `82 81`: in host mode gpsd keeps the aiding in its own engine. |
| on-chip (o2, o3) | configuration `03 00` `06 00` `10 00` `17 00`, `8e 81` ×3, `83 81`, `92 81`, `09 00` ×2 at 12.8 s; then nothing for 20 to 35 s; then `82 81` ×9, the LTO windows (1 + 4 messages of 30 GPS satellites, 1 + 3 of 24 GLONASS); the first fix 1.2 to 2 s later. No `87 81` and no `d0 81` (the framework had injected neither). |

So the one thing a cold chip needs to lock indoors is orbits: the windows.

## The LTO windows are broadcast ephemerides (`82 81` decoded, 2026-11-19)

The message (from its class, little-endian, unescaped): class `82 81`, length u16 (1532 for a full one, 188 for a group's first), the checksum (`87 81`'s rule, checked on all nine), then a header of G#B6 bytes, then records of G#A8 bytes (42 words) from offset G#BC, their count the word at G#68 (8 in a full message).
The header: a word 0, 24 bytes the same in every message of a session (the LTO file's identity, most likely), zeros, at G#48 and G#4C two words in the GPS group (G#89128D90, G#1207 with G#1_0000 set in the group's first message) and zeros in the GLONASS group. Not decided: those two words.

A GPS record, word by word, in IS-GPS-200's own scaling (semicircles where the ICD has them), checked field by field against BKG's BRDC set for G01 (toe 18:00 GPS) with the window's toe 19:00:16, M0 carried forward by the mean motion: every field agrees to its last bits or (the harmonic terms, which LTO fits) to its size.

| Word | Field | Scale | G01: window / BRDC |
|---|---|---|---|
| 0 | PRN | | 1 |
| 1, 2 | 1, 1 (GLONASS: word 1 a code per satellite, G#201 to G#3E1) | | |
| 6 | 391 in every GPS record, 61 in every GLONASS one: not decided | | |
| 8-11 | G#BEEF ×4: filler | | |
| 12 | TGD | 2^-31 s | -9.31e-9 / -9.31e-9 |
| 13 | toc | 16 s | 414016 s |
| 14, 15, 16 | af2, af1, af0 | 2^-55, 2^-43, 2^-31 | af0 1.2396e-4 / 1.2398e-4 |
| 17 | Crs | 2^-5 m | -55.4 / -55.6 |
| 18 | Δn | 2^-43 sc/s | 4.506e-9 / 4.506e-9 rad/s |
| 19 | M0 | 2^-31 sc | -1.4598 / -1.4600 rad (carried 3616 s) |
| 20 | Cuc | 2^-29 rad | -2.76e-6 / -2.80e-6 |
| 21 | e | 2^-33 | 0.0022448 / 0.0022449 |
| 22 | Cus | 2^-29 rad | 7.66e-6 / 7.36e-6 |
| 23 | √A | 2^-19 √m | 5153.73 / 5153.73 |
| 24 | toe | 16 s | 414016 / 410400 s |
| 25, 26 | 1, 15: not decided (fit flag and AODO, likely) | | |
| 27 | Cic | 2^-29 rad | |
| 28 | Ω0 | 2^-31 sc | -1.5037 / -1.5037 rad |
| 29 | Cis | 2^-29 rad | |
| 30 | i0 | 2^-31 sc | 0.9557 / 0.9556 rad |
| 31 | Crc | 2^-5 m | 232 / 237 |
| 32 | ω | 2^-31 sc | 0.1424 / 0.1426 rad |
| 33 | Ω̇ | 2^-43 sc/s | -8.11e-9 / -8.12e-9 rad/s |
| 34 | IDOT | 2^-43 sc/s | |
| 35 | the week mod 1024 | | 397 (2445) |
| 36 | G#2 in the high half and a small signed number in the low (G#FFF6 for G01), 0 on four satellites: not decided | | |

The GLONASS records have the same Keplerian layout (√A G#9DD4xxxx, 5050 √m: GLONASS's orbit), so gpsd turns GLONASS's own orbits into this form as well.

**What follows:** the chip's on-chip engine takes ephemerides, not a Broadcom format. LTO is only where gpsd gets them. `tools/gps-trace brdc` rebuilds a replay's windows with every GPS record from an IGS BRDC file (the latest set per satellite) and drops the GLONASS group, the header kept, sequences, reliable counters and trailers run on, checksums redone; the rebuild with no new values is the original byte for byte, but for the gaps.

## An indoor fix on ferros (2026-11-19)

Measured on the Pro (b1004, indoors, the zone's place and then the last fix):

| Replay | Time and place | First fix after power-up |
|---|---|---|
| `gps.replay.sky` of 2026-11-18 | time, the zone's place (2097 km) | none in 9.5 minutes (2026-11-18) |
| o2's on-chip session (stored as `gps.replay.sky`) | none (the session carried none) | 38.1 s, 42.2 s |
| the same, the driver putting the time in (`87 81` from the clock, before the first `8e 81`) and the place after it (`d0 81`, the last fix, 2 km) | both | 14.1, 33.1, 24.0 s (hand-spawned), 20.0 s (the stored driver on a kernel restart) |

The driver (payloads/gps `time_record`) builds the time message from the record before the first `8e 81` (its sequence, reliable counter and trailer plus one), `patch_aiding` fills the clock's time into it, `place_record` builds the place after it, and every frame after them moves on by two.
The fix is written to `gps.last` (identity class) as it comes, so the next start has the place.
The replay's windows carry Broadcom's LTO predictions made on 2026-11-19, good for some days: the broadcast ephemerides below replace them.

## Broadcast ephemerides in the windows: measured (2026-11-19, 09:42-09:55)

`gps-trace brdc` on o2's replay with BKG's BRDC fetched at 17:23 UTC: the 30 GPS records' ephemeris and clock words from the latest broadcast set of each satellite, the GLONASS group dropped, Broadcom's LTO in none of it; the driver putting in the time and the place as above. On the Pro (b1006, indoors), hand-spawned with input 00 (stored as `gps.replay` for the test, put back after):

| Run | Windows | First fix |
|---|---|---|
| 0 | BRDC, GPS only | none in 192 s (one frame not acked in time; the place's circle 23 km) |
| control | the rebuild with the LTO values, frames rebuilt | none in 128 s |
| control | the stored o2 replay as it is | 55.1 s |
| 1 | BRDC, GPS only | **37.0 s**, 6 satellites, ±48 m |
| 2 | BRDC, GPS only | none in 128 s |

The chip took and used ephemerides built from the IGS's broadcast sets alone: run 1's fix had no other orbit source (the chip's rails go off between runs).
Not yet reliable: the same half hour the LTO replay slowed from 14-33 s to 55 s and its frame-identical rebuild found nothing in 128 s, so the sky indoors had worsened; and the GLONASS windows (24 satellites more in gpsd's session) are left out. GLONASS followed (below: 3 of 3 with both systems).
The test replay: /mnt/Harbor/Android/husky/captures/gps-2026-11-19/brdc-gps.gnr (local).

**GLONASS windows from the broadcast vectors** (ferros_gnss `glo`, `gps-trace brdc --glonass`): each slot's broadcast state vectors (RINEX `R` records: PZ-90 position, velocity and lunisolar acceleration every 30 minutes, epoch UTC + 18 s) carried by the ICD's 4th-order Runge-Kutta (J2, the earth's rotation; steps of at most 32 s), from the vector nearest each instant, and IS-GPS-200's 15 orbit parameters fitted to that over toe ± 1 hour (Levenberg-Marquardt, numerical Jacobian, from the osculating elements at toe); the clock af0 = -τn + γn (toe − tb) (RINEX gives -τn: gpsd's windows carry the same number, 1.942e-4 s for R01), af1 = γn; the record's other words (the slot, the channel code, word 6) kept.
- Host-tested (src/tests.rs, BKG's records of 15:00-18:00 UTC): a vector carried 30 minutes lands within 12.1 m of the next one broadcast; the fits' RMS 0.1 to 1.4 m.
- **Against gpsd's own windows** (o2, made from Broadcom's LTO): at each window's toe the GPS windows sit 1 to 3 m from BRDC's sets and the GLONASS windows 1 to 8 m from the carried broadcast vectors. Two independent sources, the same orbits to metres: the layout above is right for both systems, and the chip's frame is the earth-fixed WGS-84 one with IS-GPS-200's rotation term.
- The GLONASS record's word 1 is the frequency channel: bits 5-9 hold k as 4-bit two's complement plus 16 (R01 k = +1 → G#221, R02 k = -4 → G#381), bit 0 set.
- **Measured (10:04-10:13, b1006, indoors, BKG's BRDC of 17:53 UTC):** GPS and GLONASS windows from the broadcast sets alone, no LTO anywhere: first fixes at **49.1, 23.1 and 21.1 s** from power-up (3 of 3, up to 15 satellites tracked, ±42-49 m). Controls in the same ten minutes, the stored LTO replay: none in 128 s, then 43.1 s. The IGS's broadcast ephemerides do Broadcom's LTO's job.
- **Galileo, BeiDou:** gpsd sent none (its LTO file covers GPS and GLONASS), so no window of theirs has been seen and their record (a system code, the clock's reference) is not known. They are left out until a capture shows one (gpsd's `EnableB1C`, an LTO variant with more systems) or a guessed record is tested on the chip.

## Built: the driver's windows from `gps.eph` (2026-11-19)

Now that the chip fixes from BRDC-built windows (above, GPS and GLONASS 3 of 3), the device side, on gps-indoor-lock:
- **The document:** ferros_kept `eph` (`gps.eph`, section `gnss_eph`): `fetched` (Eagle), then a column per quantity: `system`, `number`, `week` (`u`), IS-GPS-200's 21 numbers in SI units (`f6`). A GLONASS set is already the fitted Kepler form, so the device never integrates or fits: 32 GPS and 24 GLONASS sets are 15 KB. Host-tested: round trip, a flipped byte refused.
- **The windows:** ferros_gnss `windows` (`encode`, `decode`, `rebuild`): the replay's windows read back whole from its RPC frames, each record whose satellite has a set given that set's orbit and clock, the others kept, the trailers and checksums redone, the frames rebuilt with sequences and reliable counters running on. Host-tested: a BRDC set through a record and back is the same satellite to under a metre over toe ± 2 h; a synthetic replay rebuilt with nothing is the same bytes; rebuilt with two sets, every CRC, sequence, counter, checksum and trailer right and the other words kept. `gps-trace brdc` now goes thru it and makes the replay tested on the Pro (3 of 3) byte for byte.
- **The driver** (payloads/gps `eph.rs`): before powering the chip it reads `gps.eph`; the sets whose toe is within 2^13 s of GPS time rebuild the replay's windows (read from the vault before the chip is powered); with none, the replay's own windows go (the capture's LTO). It says which on the console. Its heap is 1 MiB (the first run on the Pro ran out at an 18 KB allocation with 512 KiB).
- **On the Pro** (b1008, indoors, `gps.eph` from BKG's BRDC of 18:38 UTC stored by the host, the stored driver on `restart gps`): the windows rebuilt with 30 GPS and 24 GLONASS records, none kept from the replay; first fixes at **17.1 s (±27 m) and 12.1 s (±10 m)** from power-up.
- **Keeping it fresh: decided** (owner, 2026-11-19, later the same day): no gnss mirror on fgtw.org; ferros gets HTTPS (a TLS client), and the ephemerides come straight from the public HTTPS sources below (BKG, ESA), fleet-first; staged after RAW video. The IGS's BRDC (BKG `https://igs.bkg.bund.de/root_ftp/IGS/BRDC/<year>/<day>/BRDC00WRD_S_<year><day>0000_01D_MN.rnx.gz`, 0.7 MB gzip for the day so far, merged every 15 minutes; ESA `https://gssc.esa.int/gnss/data/daily/<year>/<day>/` the second source) answers only HTTPS (checked: BKG and ESA redirect plain HTTP, the other mirrors tried answer nothing over it), and ferros speaks no TLS yet. Fleet-first: a device or desktop of the person's with TLS fetches, converts and shares `gps.eph` to the others; ferros fetches them itself once it has TLS. Whichever fetches: the GPS sets as they are, the GLONASS vectors fitted (`gps-trace eph` does it in some 0.4 s for 24 slots on the host), the document kept whole as `gps.eph` (device class), refreshed when its newest toe is about an hour behind (the broadcast's own upload rhythm), and a signature checked if it comes over the network (`ferros_kept::eph::parse` checks the document's hash, not a signature).
- **Until then the host keeps it:** `gps-trace eph <BRDC .rnx> gps.eph.vsf`, then `ferros-bridge store put gps.eph @gps.eph.vsf`. A set is good for about 2 hours either side of its toe; after that the driver falls back to the replay's LTO windows by itself.
- **Google:** nothing of Google's is needed. Broadcom's LTO (glpals.com, licensed to Google) stays the fallback only.

## The last fix outlives its circle (2026-12-29)

Owner, 2026-12-29, the Satellite puck showing no feed on husky: "GPS we think?", then "Please. I have a few things that need location."
Measured on husky that afternoon (kernel 497AB5CE, the console read over a fleet session):

- **The puck has no place because no fix comes.** Satellite printed `no place kept`; its placer claims GPS when its circle is shown and gives up after 2^7 s (ferros_puck `gps_fix`); the driver's report said `0 fixes in all` at every 32 s. The last fix kept (`gps.last`) was two days old.
- **The ephemerides were stale.** `gps.eph` is fed by a host and nobody had fed it: the driver said `no broadcast ephemerides within reach of now: the replay's own windows (the capture's LTO)`, forty days old. With the day's BRDC from BKG stored by hand it said `the windows from the broadcast ephemerides: 30 GPS and 21 GLONASS records (3 kept from the replay)`.
- **The chip was told the zone's city.** A fix's circle grows at 32 m/s (`place::Circle` from a kept fix: 64 m + 32 m/s of its age), so after some 18 hours it is wider than the zone's 2^21 m, `combine` takes the tighter of the two, and the chip got the zone's principal place, far from where the device was. The driver said `position from the zone in effect's principal place (2 sources: 1 agreed…), the circle A#2097 km`.
- **Built:** ferros_gnss `place::anchored`: while every other source's circle still holds the last fix's centre, the last fix is the centre, however old; its radius the lesser of its own grown circle and the reach of the circles that hold it. A device that crossed out of the zone has the zone's circle no longer holding the fix, and `combine` decides as before. The driver (`rough_place`) asks it first. On husky: `position from the last fix (…), the circle A#3626 km`, the place message acked by the chip. Host-tested (`an_old_fix_inside_the_zone_is_the_centre_and_one_outside_it_is_not`).
- **Still no fix,** with the day's ephemerides, the last fix as the place and the time acked: two claimed runs, 2 min 37 s and the placer's 2^7 s, indoors, silent after the replay as the on-chip engine is before a fix. On 2026-11-19 the same three gave a fix indoors in 12 to 33 s. What differs is not known: the device was carried and not on the cable, so no run under the sky and no run in host mode (the measurement stream, which says whether any satellite is heard) was made.
- **On the cable, later that day (16:12 to 16:25):** one unbroken search of 7.5 minutes with ephemerides stored minutes before, the last fix as the place and both messages acked: no fix, HOST_REQ low at every pass, every one of the 934 frames from during the replay. The chip took the time: its `a0 81` gave week 2451 and a time of week within two seconds of the clock's.
- **The clock's lag is not the cause.** The device's clock stood 1.1 s behind this computer's (a process's end stamped by the device against the computer's own clock around the call). A test build of the driver adding 1115 ms to the time it gives the chip searched 3.5 minutes with no fix; the build was not kept.
- **A claim is at most 2^7 s.** A puck's placer gives up then, and when the last claim goes the kernel stops the driver and powers the chip down, so no search a puck starts runs longer; a search that needs longer starts cold again at the next claim.
- **The modem and the place are not the cause either.** With the CP powered down (the modem driver's `off`) a 3.5 minute search gave nothing; a test build giving the chip no place at all (time and windows only, the 2026-11-19 row that fixed in 40 s) gave nothing in 3.5 minutes. Neither build was kept.
- **Android, the same evening, the same desk** (owner: "Reboot to android and do some adbness. I bet it's us."): its ordinary session (a map open, gpsd's own engine on the chip's measurements, the framework's aiding) gave its first locations within about a minute of the request, 6 satellites in the fix, the strongest 35 dB-Hz and the mean 26.
- **Android's on-chip session gave nothing either.** Captured as on 2026-11-19 (tools/gps-capture, location off, `pvtOnChip`; /mnt/Harbor/Android/husky/captures/gps-2026-12-29/o4.trace, local only): the configuration and the two `09 00` by 10.4 s as in o2, then not one frame from either side for the 140 s left of the capture: gpsd sent no `82 81` windows and the chip no fix, with gpsd's LTO file of that day in place. On 2026-11-19 the windows came 20 to 35 s after and the fix 2 s after them.
- **So what fails today is the chip's own engine, under both systems, where gpsd's engine on the same signals fixes.** Whether that is signal (the on-chip engine wanting more than a mean of 26 dB-Hz) is not shown: no on-chip run was made under the sky, and the one difference found between the systems is which engine navigates.
- **The same evening, later: Android's on-chip session with its daemon holding the time** (o5.trace, beside o4: an ordinary fix first, 8 satellites, the strongest 31 dB-Hz, the top four averaging 25.8; then the on-chip capture). The chip sent its time (`a0 81`) at 70.3 s, gpsd its nine `82 81` windows at 71.3 s, and no fix came in the 129 s after them. So with gpsd's own windows of that day the chip's own engine still gives no fix at this desk, where on 2026-11-19 it took 2 s from the windows. o4 had no windows because gpsd had no time yet (a boot with no location session before the capture).
- **The windows' header holds the dates they are good for.** Words at +G#0C and +G#10 are GPS seconds: o2's G#5829C370 to G#5832D3C0 (2026-11-19 to 2026-11-26, 594000 s), o5's G#585EEFF0 to G#58680040 (2026-12-29 on). The 16 bytes after them differ too (the file's identity), +G#40 and +G#44 were 0 and are G#11 and 3, +G#48 went G#89128D90 to G#89129363, and each GPS record's word 6 went 391 to 775. The driver's rebuilt windows kept o2's header, so since 2026-11-26 they have said they ended that day; whether the chip minds is not shown.
- **ferros on o5** (o5.gnr cut from the trace, 529 records as o2, stored as husky's `gps.replay.sky`; the driver's time and place put in, its windows rebuilt from ephemerides fetched minutes before): no fix in 2.5 minutes. A header in date did not bring one.
- **Power is not the difference.** Both PMICs' registers read under ferros with the driver up (`diag acpm r`) against Android's own view (debugfs regmap): the three GNSS rails are on and the same (G#A6, G#AC, G#AC, always on under Android); what differs is bucks' modes, the fingerprint and UWB rails, the camera's and charger's PMIC pins, none of them the GNSS chip's.
- **Where that leaves it:** the same chip at the same desk fixes in half a minute with gpsd's engine on its measurements and not at all by its own engine, under Android as under ferros, on signals whose best four average 26 dB-Hz. ferros has only the chip's own engine. Still to show: that the chip's own engine fixes under the sky today (it did on 2026-12-27), which would make it sensitivity and nothing else.
- **A puck no longer waits on a fix for its place:** the driver's op 5 LAST and ferros_puck's placer (e6b987f0, 44c9d3b2); on husky Satellite 0.1.20 said "a place kept" 7 s after its circle showed and drew its picture, with no fix.
- **Seen on the way:** one `diag android` of three reset the device and it came up in ferros (b265), the next one went to Android; not looked into.
- **Not yet tried:** the same search under the sky, which says whether the aiding or the signal is at fault.
- **Not built:** the driver's own fetch of the ephemerides. The `fetch` process speaks TLS now, so the 2026-11-19 decision (BKG, ESA second, straight from the device) can be built; until it is, `gps.eph` goes stale two hours after a host feeds it.

## Next

1. ~~Navigation~~ — done above.
2. ~~A position~~ — the on-chip engine, above.
3. Without gpsd's aiding: the replay carries the capture's LTO orbits and ephemerides (good for days and hours) and the last position; a cold replay without them, and ferros's own store of what the chip learns, are what make it independent of that capture.
4. The fix to processes (a SYS_FACTS slot like gravity's) and the session on a policy (on while something asks, off otherwise).

Earlier plan, kept for reference:


1. One capture on rooted Android: `strace -f -tt -x -s 65536 -e read,write,openat -p <lhd>` across a stop/start of lhd + gpsd: the whole transport stream both ways and the timed nSTANDBY writes. (An hv trap of the SPI page misses the PDMA transfers; a kprobe on `bcm_spi_sync` or a rebuilt module with `ssi_dbg` sees the SSI layer.)
2. The patch into the vault (Google's file: Harbor, never the repo); the download replayed from the capture, each reply checked.
3. The pvtOnChip request: does an on-chip fix reach the AP over SPI?

Assistance (SUPL, LTO) is network-only and optional: without it, a standalone cold start.

## akita's KEPLER, captured under the hv (2026-11-18)

The 8a's GNSS is a Samsung part Google's tree calls KEPLER (`samsung,exynos-gnss`, `gnssif`), not husky's BCM4776 (BOARDS.md "akita's radios").
Captured with Android 17 on slot a under an oracle hv (tools/akita-hv-camcap.sh, images `gnss` and `gnss-boot`), decoded with `tools/gnss-oracle`; local only, /mnt/Harbor/Android/akita/captures-2026-11-18/ (`gnss-*`), since the session's reports carry the place.

**The bus is SPI, nothing else.** spi_21 (USI3_HSI0, G#111E_0000, 3.125 MHz, mode 0) in PIO: no DMA, no shared memory, no mailbox, and the kernel's driver (`gnss_spi.ko`, `gnssif.ko`) neither powers nor resets the chip.
- Transfers are 32-bit words both ways (TX_DATA +G#18 writes, RX_DATA +G#1C reads; with SWAP_CFG on, each word's little-endian bytes are wire order); PACKET_CNT (+G#20) is written with bit 16 and the word count before each transfer and 0 after.
- The handshake: AP to GNSS is gpp4-3 (PERIC0 G#1084_0084 bit 3) raised before the AP sends and pulsed before each read; GNSS to AP is gpa5-3, the chip's interrupt (Android's IRQ 226).
- A send: raise gpp4-3, wait for gpa5-3, one transfer of the message's words, then a read of as many, gpp4-3 low. A read: the chip raises gpa5-3, the AP pulses gpp4-3 and reads 1024 bytes (256 words), again while gpa5-3 stays high; the reads are mostly fill, so a packet can span two.
- The framing is CHPP (the context hub peripheral protocol): preamble 68 43, an 8-byte transport header (flags, packet code, ack sequence, sequence, length, reserved), the payload, CRC-32; every packet of both captures checks (25 candidates in 99 KB of fill fail, none of them a real packet). Both ends offer CHPP 1.0.0, an MTU of 1280, a window of 1 and a 1000 ms timeout in their transport reset; the AP's NAK code 5 (21 times in the session) is CHPP's out-of-order answer.

**At gnssd's start (a boot):** transport reset and its ack, discovery (handle G#0F, a 42-byte answer naming the chip's one service), the time sync (handle G#02), then the service's open on handle G#10 (cmd 0 asked and answered), its first notification (994 bytes, more following), and the AP's first message to it.
**A session to a fix** (Maps asked for location; the first fix 10 s after it opened, indoors): every message from then on is on handle G#10, the AP's as client notifications (cmd 2), the chip's as service notifications (cmd 3): Samsung's own protocol (gnssd's BETP client) inside CHPP.
The AP sent four (46 or 47 bytes; their inner ids G#12DE, G#04D4, G#0398, G#12DE); the chip 189 (28 KB), most of them 34-byte G#3448 messages, the rest G#035B, G#0249 and fragmented 994-byte G#710A to G#730A ones (measurements and reports: the place among them, never printed).
**The firmware load was not seen:** `/vendor/firmware/kepler.bin` (1026920 bytes on this build) goes over the same SPI as BETP bootloader messages (gnssd's `spi_codeload`), but neither capture holds it, from the hv's start or in the session: the chip kept its firmware across every warm reset (rails on), and gnssd found it running. A cold start (power off and on, the owner's hand on the power key) under the `gnss-boot` image would hold it.

**What a ferros driver needs:** spi_21 in PIO at 32 bits a word with the two handshake lines (no modem, no shared memory); CHPP's transport (reset, sequence and ack, CRC-32, NAK, 1280-byte MTU), discovery and the open of handle G#10; then gnssd's BETP messages: the four the AP sends are in the capture, the chip's answers to read; and, from a cold chip, the code load (kepler.bin over BETP's bootloader messages) once its capture exists.

## akita's KEPLER, decoded, and its driver (2026-11-19)

Branch akita-gnss (from gps-rough-fix, forge merged in).
The two captures of 2026-11-18 read with `ferros_kepler` (host-tested) thru `tools/gnss-oracle --betp`, and gnssd's own code (the factory image ships it unstripped: `/mnt/Harbor/ferros-ref/akita/location/gnssd/release/gnssd`).
Nothing here prints or keeps a place: the oracle masks the fix's latitude and longitude even with `--hex`.

**Correction: the messages above are BETP records, not one message each.**
- A handle G#10 notification is a list of records.
- The AP's records (gnssd `chppBetpClientSendGnssMessage`) have a 20-byte head: the word u32, the length u32, a u32 (0), the offset to the next record u16 and its size u16 (0 on the last), the head's size u16 (A#20), the length again u16; the datagram is sized for one more head than it fills, sent as 20 zero bytes. `ferros_kepler::ap_datagram` rebuilds the captured ones byte for byte.
- The chip's (gnssd `chppDispatchBetpNotification`) have a 16-byte head: the word, a record counter u32 (+1 a record, G#FFFF_FFFF on the first after a start), the offset to the next u16, a u16 not used, the data's offset u16 (A#16), the data's length u16.
- The word's high half is a protocol (2 SiRF's, 3 Samsung's own), the low half SiRF's MID and SID (gnssd's "midsid": the low byte the MID).
- So the fix session's AP side is four records: G#0002_12DE (no bytes), G#0002_04D4 (G#0F), G#0002_0398 (G#8E, some 50 s in), G#0002_12DE again at Maps' close; at gnssd's start G#0003_7304 with four zero bytes. No aiding: no time, no place went to the chip.
- The chip sent 362 records of 27 words in the session: G#3448 ×140 (12 bytes), G#720A ×101 (336), G#035B ×14 (32), G#024C ×14 (3), G#7D0A ×11 (68), G#710A ×11, G#FF07 ×11, G#0143 ×8 (160), G#0345 ×7 (48), G#0740 ×7, G#0249 ×6, G#730A ×6 and a few of others; at gnssd's start G#6538 (A#1053 bytes, a text `records=0 gps_week=… gps_tow=… expiration=…`) and G#0D46.

**The fix is G#0143, SiRF's MID 67 SID 1** (`SIRF_MSG_SSB_GNSS_NAV_DATA`), A#160 bytes, laid out as SiRF's geodetic navigation message (MID 41) grown to 32-bit flags (`ferros_kepler::Pvt`):

| Offset | Field |
|---|---|
| 0 | navigation valid u32: 0 a full fix, bit 0 a fix not yet over-determined (the session's first two) |
| 4 | navigation type u32 (G#204, G#206 once fixed) |
| 8, 10 | GPS week u16 (A#2445), time of week u32 in ms |
| 22 | UTC: year u16, month, day, hour, minute u8, second u16 in ms, leap seconds u16 (A#18) |
| 48, 52 | latitude, longitude: i32 in 10^-7 degrees |
| 56, 60 | altitude above the ellipsoid, above mean sea level: i32 cm |
| 64, 66, 68 | speed u16 cm/s, course u16 in 0.01 degree, climb i16 cm/s |
| 80, 84 | horizontal and vertical error estimates u32 cm (A#65 m down to A#14 m, indoors) |
| 90 | GDOP, PDOP, HDOP, VDOP, TDOP u8 each in fifths (PDOP² = HDOP² + VDOP², GDOP² = PDOP² + TDOP² in all eight) |

The chip sends it once a second once it has a place (8 in the session), and none before.

**The satellites are G#0003_710A** (`ferros_kepler::Sv`): a 37-byte head whose last byte is the count, then 29 bytes a satellite: its number u8, its system u8 (Android's constellation numbers: 1 GPS, 3 GLONASS, 5 BeiDou, 6 Galileo …), a u8 not known, flags u16 (Android's: 1 ephemeris, 2 almanac, 4 used in the fix, 8 carrier known), then C/N0 (dB-Hz), elevation, azimuth (degrees) and the carrier (Hz) as f32, and an f64 not known.
In the capture: 0 satellites at the ask, 1, 3, 7 (6 used), then 12 and 13 (GPS 7, GLONASS 2, Galileo 4); the GLONASS carriers at 1604 and 1605 MHz, the others at 1575.42.

**The link's habits** (both captures, every packet): the AP's payload packet takes the chip's latest ack as its sequence; the chip's ack moves with every AP packet, bare acks too; the AP answers each chip payload packet with a bare ack (sequence 0, length 0); the chip resends a packet until acked. The AP's TX transfers in the fix capture are all whole: what looked like missing AP packets is this ack habit.

**The bus, from the loud capture's set-up words:** per transfer, CH_CFG 0, SWAP_CFG G#DD, MODE_CFG G#5FFC_0000 (32-bit channel and bus), FB_CLK 0, SLAVE_SEL G#23 (the controller's select, automatic), PACKET_CNT the word count | G#1_0000, the TX words, CH_CFG 3 (2 for a read), the RX words, then CH_CFG 0, PACKET_CNT 0 and a software-reset pulse. At most 16 words a transfer: a 1024-byte read is 16 of them. On the 8a under ferros (2026-11-19): a bare 16-word read runs in 219 µs and the receive level counts bytes, as Linux reads it.

### The core is the CP's

The KEPLER is the GNSS core of the S5300 modem, not a chip of its own, and it is the CP that powers it, resets it and starts its firmware.
gnssd's CHPP transport (`gnss_device_data_port_chpp_present=1` in gps.cfg) loads it thru the modem's `gnss_boot` io device (SIT channel A#240, `EXYNOS_CH_ID_GNSS_BOOT`), never over SPI:
- `pcie_init` opens `/dev/gnss_boot`; `pcie_send_message` writes a command and waits up to 2 s for the CP's answer (its first byte the command's low byte, its third the status).
- `pcie_power_on` G#0202, `pcie_assert_reset` G#0203, `pcie_release_reset` G#0204: two bytes each.
- `pcie_load_firmware`: the image copied into the CP's `GNSS_FW` memory (4 MiB at 8 MiB into cp_rmem, G#EAC0_0000, cached) by cpif's `IOCTL_LOAD_GNSS_IMAGE` (G#4010_6F41: size u32, offset u32, the buffer's address), then G#0E05 (14 bytes: a u32 from the image's descriptor, 0, the size), answered G#05 with status 0.
- `pcie_send_blc` G#0E09 (14 bytes: an address in DDR with bit 0 set, the base from `get_ddr_base_address`, and a config value): start the firmware; `pcie_check_crc` checks it.
- Only then does the core speak CHPP on spi_21.

So the 2026-11-18 note above ("the chip kept its firmware across warm resets", "a cold start would show the load on SPI") was wrong: every Android boot reboots the CP (cbd) and gnssd loads the core again thru gnss_boot, which the hv's spi_21 and GPIO traps cannot see. A cold power-on capture of spi_21 would show nothing more.

### The driver (payloads/gnss_kepler)

- The `gps` endpoint as payloads/gps serves it (FIX 38 bytes, STOP, SATS, WATCH, FRAMES by BETP word), the measures in the same slots, the tracks from G#710A beside the predicted birds (payloads/gps predict.rs, the same file), `gps.last` kept as each fix moves, the zone told of the position: the map's GPS rings, the GPS page and the GPS puck read it unchanged.
- The same grants as the kernel's `gps` list; the kernel's `gps` switch on the 8a is `kepler_power` (gps.rs): gpp4-3 an output, gpa5-3 an input with its pull-down, spi_21's clocks and setup, its clock halved to 3.07 MHz (the DT's limit 3.125 MHz). No rails: the 8a's tree gives the core none.
- The session: CHPP reset, discovery (checks the BETP service), the time, the open, gnssd's start record and Maps' two; then the fix and the satellites decoded. Input bit 4 stops after the open; bit 5 makes one bare read first.
- Spawn: `ferros-bridge spawn gnss_kepler.bin 01 --name gps --serve gps --hw usi3-spi --hw gpio-far-alive --hw gpio-gpp0 --hw gpio-hsi2 --store gps --power gps --irq gps-host-req --use udp`.

**On the 8a (b270, warm from Android, this branch's kernel RAM-loaded, the driver hand-spawned):** the switch on, gpp4-3 raised, and gpa5-3 never rose in 100 ms, eight sends at a time every 16 s for minutes: the core is dark. Under ferros the modem process boots the CP from its ROM at every start, so whatever Android had loaded is gone, and nothing sends the gnss_boot commands. No fix, no CHPP byte.
Also seen that boot: the kernel's own `gps` start on a claim ran the Pro's driver from akita's vault, which ended at once (no `gps.replay`) before touching any power; on the 8a the vault's `gps` capsule should be this driver.

### What comes next, and what it needs

1. **gnssd's boot of the core, traced whole** (`tools/akita-gnss-trace.sh build`, then `run` from Android on slot a with root, then `decode`): gnssd stopped, the core held in reset with gnssd's own G#0203, gnssd run again under gtrace, a Maps session to a fix. It logs every command and answer on `/dev/gnss_boot` with its bytes, the image ioctl's struct, and the whole CHPP session on `/dev/gnss_ipc` (no lost lines, unlike the hv's captures). No flashing, no slot change, nothing on ferros's side. **No hands needed:** the 8a only has to be in Android with Magisk's Shell grant, as it was on 2026-11-18. Not run yet: the 8a was the camera session's.
2. **The modem process sends them** (payloads/modem): channel 240 on its SIT link, kepler.bin (in vendor_b, 1026920 bytes on the 8a's build; stored in the vault beside the CP's images) copied into GNSS_FW, then the commands in gnssd's order with their answers checked. Then this driver runs as it is.
3. Aiding (time and place into the chip) once the trace shows the messages: the captured session sent none.

## The 8a's first fix under ferros (2026-11-19, later)

**The core booted by ferros.** The modem driver carries gnss_boot (SIT channel A#240) on its RAW rings and copies into GNSS_FW for the GPS driver: rmnet op G#10 sends a command and holds the call for the CP's answer (2 s, gnssd's own wait), op G#11 writes bytes at an offset of GNSS_FW, through a fourth modem window `modem-gnss` (G#EAC0_0000, 4 MiB: cp_rmem's tail could not join the IPC window and stay a power of two). gnss_kepler boots the core in gnssd's order, from the vault (`gps.kepler` = kepler.bin, `gps.kepler.cfg` = the 912-byte chip configuration gnssd builds from it and gps.cfg, both from the trace, keys/ and the device only):

| Step | Command (bytes) | Answer |
|---|---|---|
| boot count | `01 02` | `01 05 00` count u32 |
| BLC | `09 0e 00 00 02 01` + 8 zeros | `09 05 …` (status G#01 on a cold CP, else 0) |
| reset held, released | `03 02`, `04 02` | `03 01 00`, `04 01 00` |
| boot count | `01 02` | count + 1 |
| kepler.bin | written at GNSS_FW + 0, then `05 0e` type 0, offset 0, size | `05 01 00` |
| configuration | written at GNSS_FW + 0, then `05 0e` type 4, offset 0, size A#912 | `05 01 00` |
| start | `09 0e 20 00 02 00 01 00 00 60` + 4 zeros (entry G#6000_0001) | `09 05 00 …` |

On the 8a: the whole boot in 90 to 700 ms (the first after the CP's own boot answers its BLC slower), then CHPP's reset, discovery, time and open at once, provided the AP's sends are some 4 ms apart (a payload right after a bare ack is dropped until its resend a second later).

**What the session needs (the HAL-connected trace).** gnssd under gtrace by hand never saw the location HAL, and the chip then sent two records and stopped; gtrace now attaches (`-p`) to the gnssd init starts, which the HAL connects to (`tools/akita-gnss-trace.sh run`, ATTACH=1; /mnt/Harbor/Android/akita/captures-2026-11-19/attach). Android then fixed 8 s after Maps opened, from a core freshly loaded. gnssd's records, in order: G#00E4 (a zero, 51 ones), G#08AD (the chip state it keeps in /data/vendor/gps/NVM99), G#0D46, G#09D3, then for Maps G#FF84, G#10DE, G#0465, G#12DE, G#01D7 (the place aid), G#0CD3, G#02D7 (the time aid), G#0D46, G#04D4, and more aids each second (and G#3348, the sensors' stream). gnss-oracle `GNSS_REPLAY_OUT` writes them as a script (word u32, length u16, bytes) that gnss_kepler plays from the vault (`gps.kepler.session`, keys/ and the device only: it carries the place aid and the chip's state), up to gnssd's second G#0465.
- **The time aid G#02D7** (A#23 bytes): the chip's clock in µs (u64) at the instant the aid holds, the GPS week u16, the time of week in µs as a u64 written high word first, its uncertainty in µs u32 (2.4 s, then 1.8 s), a flag. Read from four aids against the chip's own G#0446 (week u16 at +1, time of week u32 s at +3).
- **The stamp**: G#02D7, G#0D46 and G#01D7 begin with the chip's clock in µs, which the AP knows from CHPP's timesync (0.91 s after the open for the first G#0D46, 16.4 s as Maps opened). The driver writes the chip's clock now (timesync's answer plus the counter since) and the GPS time now (the wall clock + 18 s) into the played aids.
- Played stale (the trace's stamps and time), the chip heard one or two satellites at 18 to 22 dB-Hz for ten minutes; with the time alone made live, none; with the stamps live too, four to five at 25 to 36 dB-Hz.

**Result (b278, indoors, this branch's kernel in RAM, the modem and the driver hand-spawned, the driver named `kepler` so the kernel's claim keeper leaves it alone):** first fix 422 s after power-up, ±242 m, then ±91 m a minute later; satellites GPS 4 and 9 and a third at 36 dB-Hz. Android at the same spot, same core freshly loaded: 8 s.

**The line's storm:** gpa5-3's interrupt fires some 250 times a second with the line low (as on the Pro, "No fix, 2026-11-18"); reading on every interrupt (rx_work's do-while) pulsed AP to GNSS at the chip as often. The driver reads only while the line stands (input bit 1 brings the do-while back). The storm itself is still open.

**Open:**
- The aids: G#01D7 (the place) is the trace's; the driver should build it from the rough place and the last fix (its layout not decoded yet), and G#08AD should be the chip's own state kept by ferros (the chip sends it, gnssd stores it). The sensors' stream G#3348 is not sent. These are the likely gap to Android's 8 s.
- Kernel and init: the modem's `modem-gnss` window and the gps grants' `rmnet` need init's list (its page is full) and a flashed kernel; the vault's `gps` capsule on the 8a is still the Pro's driver, so the claim keeper starts that; until then the 8a's GPS runs hand-spawned.
- SATS (op 2) sends ferros's system numbers where gpstest expects the BCM's.

## komodo's KEPLER: the core booted and the link opened by ferros (2026-12-27)

komodo's GNSS is the same arrangement as the 8a's on the S5400: its tree names the core K042 (the 8a's is K041) with a different RF chip, and the CP powers, resets and loads it over `gnss_boot` just the same.
The lines differ: AP to GNSS is gpp2-3 (PERIC0 + G#40), GNSS to AP is gpa5-4 (the far alive bank, EINT 54, SPI 64: the interrupt line `gps-host-req-komodo`); spi_21 and the GNSS_FW region (cp_rmem + G#80_0000, 4 MiB) are the 8a's.

**The images.** kepler.bin (A#1075256 bytes) comes out of the factory image's vendor partition with debugfs, no device needed; its pointers put its load base at G#6000_0000 as the 8a's (counted against its own string table: A#1099 words point at a string's start with that base).
The chip configuration is not the 8a's (other Chip_Configuration values in gps.cfg, A#956 bytes where the 8a's is A#912), and only gnssd builds it.
It was read with no root and nothing flashed: gnssd copies kepler.bin into GNSS_FW and then the configuration over its start, so an hv build (`FERROS_HV_GNSS_DUMP`, the GNSS port's page as the oracle's) logs the region's first 2 KiB eight times once the port is first used.
All A#64 rows came back eight times and agreeing, the first word is the size, and past it the bytes are kepler.bin's own.
Both are in komodo's vault as `gps.kepler` and `gps.kepler.cfg`, and under /mnt/Harbor/Android/komodo/gnss-2026-12-27 with the captures.

**Under ferros**, the modem hand-spawned with `--dma modem-gnss` last and gnss_kepler with `--irq gps-host-req-komodo`:

| Step | komodo |
|---|---|
| boot count, first BLC | answered, the BLC with status G#01 as on a cold 8a |
| reset held and released, kepler.bin, the configuration | all taken |
| the start BLC | answered `09 05 01 00 00 00 00`: status 1, where the 8a's says 0, and the core runs all the same; the driver takes 1 on komodo |
| CHPP | up A#580 ms after the start: reset, discovery (BETP), the chip's clock, the service opened |
| the chip's first records | G#FF4F (A#91 bytes: its firmware's build stamp, 2025-11-21, then A#64 bytes) and G#0446 (A#31 bytes) |
| the session (G#12DE, G#04D4 G#0F) | sent and acknowledged; the chip then sends nothing more: no fix record, no satellites |

A first try read A#112 packets with no interrupt and never got past the chip's link reset: the driver set pin 3's function and pull where komodo's line is pin 4.

**What Android's gnssd sends on komodo**, from the same hv with the port's registers logged (Linux sends packets of 64 bytes and under thru the FIFO, larger ones by DMA, which the trap does not see):
- at its start the same two records as on the 8a: G#00E4 (a zero and A#51 ones) and G#08AD (A#334 bytes, a state word then zeros), then one more record of about A#16 bytes not seen (a 76-byte transfer), then G#12DE with no location asked of it at all;
- then, with nothing asking for location, a packet of A#304 bytes about every 0.7 s (not seen; the tree's gps.cfg turns on sensor and context aiding the 8a's lacks), G#02D8 (`49 01 02`) and G#0398 (one changing byte) every A#40 packets or so;
- with Maps asking (its location button tapped, the provider's request HIGH_ACCURACY at 1 s), no small record that the 8a's session had: what starts navigation on K042 is in a packet over 64 bytes.

So the next step is the AP's larger packets, the ones Linux sends by DMA (pdma1 at G#1013_0000, a PL330; the port's transmit channel is the one whose destination register reads G#111E_0018).
Three tries at reading them from the hv that night, none good, the patch kept beside the captures (hv-gnss-tx-attempt.diff):
- the bytes at the channel's source address as Linux writes the port's mode word: all zeros (the engine has not loaded the new address yet);
- the bytes before the source address at the port's reset that ends the transfer: no CHPP preamble in them;
- and any read of the engine while it sleeps is an SError in Linux, which panics (A#78 to A#98 s in, three runs), so a trap on the port alone cannot tell when the engine may be read.
What is left to try: trap pdma1's own page, where Linux writes the address of each transfer's program, and read the buffer address out of the program in RAM, never touching the engine.
Keeping the port off DMA (`FERROS_HV_SPI_PIO`: `dma-mode` given another name in that node alone; renamed for every port, Linux falls on a null pointer A#6.8 s in) shows the larger packets whole, but the chip stops answering after the first one sent in 64-byte pieces, so it only shows gnssd's first two records.
Android's CP on komodo falls about every 90 s on this device (gnssd: "SIT reported CP STATE_CRASH_EXIT"), and gnssd loads the core again each time, which is why every capture begins with a link reset.


## komodo's KEPLER: the session runs under ferros (2027-01-01)

Measured on the replacement komodo, its Android started from RAM with root, then ferros cold thru the seed; the captures under /mnt/Harbor/Android/komodo/replacement-2026-12-30/gnss-2027-01-01 (g0 to g2 the traces, f-con the consoles).

**The packets the hv could not see, read in Linux.** tools/gnss-trace.sh puts a kprobe on gnssif_spi's `gnss_spi_send` (the buffer in x0, whole up to 3 KiB) and on `io_dev_recv_betp` (what the chip sent), so every packet in both directions is in the trace, the ones sent by DMA too. No hv, nothing flashed.

**What komodo's gnssd sends**, gnssd restarted under the trace and location switched on:
- at its start, after the link's reset, discovery, time and open: G#00E4 (a zero, A#51 ones), G#09D3, G#08AD (A#334 bytes);
- as location comes on, one datagram of G#0465, G#FF84, G#10DE, G#FF8F, G#0465, then G#12DE twice, G#06D7, G#02D8, G#0CD3, the aids G#02D7 and G#0D46, G#04D4 G#0F, then G#0AD3, G#1AD3, G#01D3, three G#02E3, seven G#18D3 and G#09D3, all within 140 ms;
- then the sensors' stream G#3348 (A#304 bytes, some 15 a second), G#0398 every 2 s and G#02D8 every 8 s, and the same asking again every 30 s (G#0465, G#0365, G#12DE, the aids, G#04D4).
No place aid (G#01D7) in it: that Android had no last place.

**Under ferros.** The records after the open, the sensors' stream left out, stored as the vault's `gps.kepler.session` (2823 bytes) and played by gnss_kepler as the 8a's is. The play now ends at the first G#0465 after a G#12DE (the 8a's second G#0465, where it ended before; komodo's second comes ahead of its G#12DE). The firmware and configuration in the vault are the ones read on the first unit (the chip's own stamp is the same build, 2025-11-21).
- The core booted, CHPP up, 66 records played in 0.5 s, and the chip went on to navigate: G#035B, G#024C, G#7E0A, G#7D0A, G#FF07, G#7F0A and G#720A came, the records it sends gnssd while navigating, where before it sent two records and stopped.
- In the first 32 s: 310 interrupts, 208 packets, 142 datagrams, no CRC failure, no resend; no satellites, indoors at night, where that Android's own counters showed no signal report either.
- Started by hand: init's modem ended (`rmnet` op 5) and spawned again with `--serve cell --dma modem-gnss --store modem` after its partitions, then gnss_kepler named `kepler` with `--irq gps-host-req-komodo`.

**Open:** no satellite heard yet (the device has not been under sky); the chip's navigation records on komodo are not decoded (G#7F0A, G#720A, G#7D0A, G#7E0A are not the 8a's); the kernel's own start (komodo's interrupt line in `gps_grants`, the modem's `modem-gnss` window) needs a kernel; assistance over the network is not begun.

**Satellites heard (the same night).** komodo's core lists its satellites one a record: G#7F0A, A#34 bytes, `0A 00`, the index, the count, how many follow, then the 8a's A#29 bytes a satellite (number, system, a byte, flags, C/N0, elevation, azimuth, carrier). The driver reads it (`Sv::read_one`). A core loaded cold by ferros sent its first list 244 s after the session was played; from then the summaries say three to four satellites, none used, best 23 to 24 dB-Hz, indoors. That Android at the same spot listed two to twelve at 15 to 24 dB-Hz. No fix record with a place yet under ferros.

**A first fix (the same run).** 955 s after the driver's start the chip sent its first G#0143 with a place, ±2483 m, no satellite marked used: a rough fix from four to five satellites at 21 to 25 dB-Hz, indoors, the core loaded cold with no orbits given it. One record; no second in the ten minutes after.
That Android fixed 34 s after its gnssd was restarted at the same spot, but its core was not loaded again there (no G#00E4 or G#08AD in that trace): a hot start on what the chip already held, with only the time aids sent. So the gap is what a cold core is given: the orbits and the place, which is the assistance still to read from a cold start under Android.

**The decoder had dropped packets, and the cold start (the same night, later).** A packet whose buffer ends at a page's edge prints its later groups as `(fault)` in the trace, and the first decoder threw the whole packet away: some 150 in g0, the start's G#00E4 and G#08AD among them in g3. Read up to the fault, every packet is whole. The session first played under ferros was short of those.
- **A true cold start under Android** (g3: gnssd stopped, the core held in reset with G#0203 on gnss_boot, gnssd started, Maps asking, the network up): G#00E4, the datagram of G#0465 and its four, G#12DE twice, G#0D46 and G#17D3, the time aid, G#04D4, the G#0AD3 to G#18D3 run, G#09D3, then G#08AD with the state gnssd keeps. The chip's first satellite list came 90 s after the start, and no fix in the 150 s traced.
- **No orbits are given.** Nothing in that start is an ephemeris or an almanac: the largest record is G#08AD's 334 bytes. On this unit, just wiped and with no account, Android's own cold start is unassisted; there is no assistance here to copy.
- **That session under ferros** (52 records, 1129 bytes, the records before the run repeats at 79 s): the first satellite list 22 s after the play where the short session took 244 s, then five satellites at 23 to 26 dB-Hz.
- tools/komodo-gps.sh is the start by hand in its two steps (`modem`, then `gps [session file]`).
- **Its fix:** 786 s after the driver's start, ±301 m, from three to five satellites at 22 to 26 dB-Hz, indoors, none marked used (the short session's was ±2483 m at 955 s).
