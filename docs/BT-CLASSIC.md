# Classic Bluetooth and a game controller

Status: a design, 2027-01-01, for the owner's review. Nothing here is built. BT.md is what exists: low energy only, ferros as the central, raw channels, no pairing.

The owner's aim: a Bluetooth controller driving Aemulus ("throw the sonic 2 md cartridge on aemulus and see if we can get this bluetooth controller working on it"). The pad on the bench is a Switch-compatible one (its listing: "Wireless Controller for Nintendo Switch 2/1 Lite/OLED & PC, Bluetooth Gamepad with 6-Axis Gyro, 4 Vibration Motors"). GENESIS.md "Bluetooth controllers" already names the far end: reports served to the kist in front thru a `gamepad` right. This is the road to it. It is BT.md's "Stage 1" (the shutter remote over classic HID) with a pad as its first device.

What I state about the Switch pad's protocol is from memory of the public reverse-engineering notes and is marked so. Step 0 measures this pad before anything is written against it.

## 0. Why classic

A Switch controller speaks classic Bluetooth (BR/EDR), the human interface device profile over two L2CAP channels. Low energy cannot reach it. Some clones also offer a low energy mode behind a button chord; one scan with the pad in pairing mode says whether this one does (step 0). If it does, that route is shorter (attribute tables and low energy pairing) and this document's sections 2 to 4 wait for the shutter remote.

## 1. What is new, layer by layer

The chip is the same BCM4398 on the same UART, the same H4 framing and the same ACL joining that `payloads/bt` link.rs already does. New:

0. **The controller's classic side brought up.** Its own ACL buffer count and size read (Read_Buffer_Size; the low energy pool is separate), the event mask widened, Secure Simple Pairing switched on, a class of device written, the address worn (section 5).
1. **Finding a device: inquiry.** Inquiry with RSSI and extended results, the name asked for where the result carries none. Each result is an event to the system's Bluetooth page, as an advertiser is today.
2. **A link.** Create_Connection out (the first pairing), and Connection_Request in, accepted only from an address the person paired (a paired pad calls its host back when a button is pressed).
3. **Pairing and encryption.** Section 3.
4. **L2CAP's classic signalling** (CID 1): connection request and response, configuration (basic mode and an MTU, nothing else accepted), disconnection, echo, and an information request answered with no extended features. The retransmission timer BT.md already has serves it.
5. **The HID host.** Two channels to the device, control (PSM G#11) and interrupt (PSM G#13). Input reports arrive on interrupt, each behind one header byte; output reports (rumble, lights, the Switch pad's subcommands) go out the same channel.
6. **The pad layer.** A device's reports turned into one pad state (section 4).
7. **The `gamepad` endpoint and right,** and Aemulus reading it (section 6).

Not in the first build: SDP as a client (the two PSMs are fixed, so the channels open without it; it is needed only to read a report descriptor, section 4), any server role, audio, and the enhanced L2CAP modes.

## 2. The order to build, each step measured on a device

0. **The oracle.** This pad paired with komodo's Android, the host controller log captured there (root is on it) and decoded, as the GNSS and eSIM sessions were: its class and name, which pairing it does, who opens which channel, the configuration options both ways, the first reports, everything Android sends it. And one low energy scan under ferros with the pad in pairing mode.
1. Classic bring-up and inquiry: the pad seen by name on the console.
2. A link out and pairing: a link key in hand, encryption on.
3. The two HID channels open; raw reports on the console as buttons are pressed.
4. The pad layer and the `gamepad` endpoint; a test kist printing the state.
5. The link key kept; the pad's own call back accepted after a restart.
6. Aemulus's mapping (its own repository's change).
7. The Bluetooth page in Settings: find, pair, forget (the map is the pucks session's).
8. Later: rumble, lights, the gyro, a second pad, the generic descriptor reader, keyboards and the shutter remote.

## 3. Pairing, and what it trusts

- **Only at the person's hand.** Pairing starts from the Bluetooth page with a person attested, for the one device they tapped in the list. Nothing pairs while locked (AUTH.md "Radios while locked", condition 3), and nothing pairs because a device asked.
- **Just Works.** A pad has no screen and no keys to type a number, so the pairing is Secure Simple Pairing with no input and no output on its side, which proves nothing about who is at the other end. Someone near at that moment, answering to the same name, could be paired in the pad's place. What they gain is what a pad gives: button presses to the kist in front. They read nothing. By the owner's rule (harm, not observation) I propose accepting it for input devices and saying on the page that a pad is trusted for its buttons only.
- **The link key** is the pairing's secret: kept as AUTH.md "Pairings" says, `pair.bt.<peer>`, identity class, sealed in the vault, never on the console.
- **After pairing** the link is encrypted with that key before a HID channel is accepted. A device that connects in and fails authentication is dropped.
- **Connections in** are refused at the controller's request for any address with no kept pairing. The device listens for them (page scan) only while a person is present and holds at least one pairing, and is never discoverable (no inquiry scan).

## 4. The pad layer

Two kinds of device, one state out.

- **Switch-type pads** (this one, by its listing). From memory: after connecting, such a pad sends a plain report (id G#3F) on every change: two bytes of buttons, a hat for the cross, four 16-bit stick axes. That is enough for Sonic with nothing sent to the pad. Its fuller mode (id G#30: every button, 12-bit sticks, the gyro, 60 a second) needs a short exchange of subcommands, which also carry rumble and the player lights; that is step 8. Clones differ in small ways, which is what step 0 is for.
- **Generic HID** (other pads, keyboards, the shutter remote). The device's report descriptor read over SDP and parsed, its usages mapped. A real piece of work on its own; after the Switch type.

The state a kist reads: which pad (its pairing's id), buttons as named bits (south, east, west, north, the two shoulders, the two triggers, start, select, home, the two stick presses), the cross as four bits, two sticks and two triggers as signed fractions of full travel. A kist maps those to its own (Aemulus: A, B, C, X, Y, Z, Start, Mode). The list of named buttons grows by appending; nothing in the layout caps how many pads are connected.

## 5. The address the pad remembers

A paired pad stores its host's address and calls it back. AUTH.md already decides whose that is: "the address the person's devices know: the identity's, not the chip's", derived and never stored. So the driver wears a derived address once a person is present (Broadcom's write-address command at bring-up), and none that lasts while locked.

One thing that decision leaves open for classic: derived from the identity alone, two devices of one fleet wear the same address, and a pad calling back reaches whichever hears it first. Derived from the identity and the device (as the WiFi MAC is, from the identity and the ira), a pad is paired to one device and its key does not serve another. Question 2.

The owner's lean (2027-01-01): the keys with the identity, so the identity's address, and the double answer as the start of a handoff between a person's devices rather than a reason to tie a pad to one. Not designed yet. What is known going in:
- Two devices answering is not a fault of the link. A pad's call is taken by whichever answers first, both hold the same key, and the pad ends on one of them; the other has no link. What is missing is only the choice of which.
- With the two devices in reach of each other (the fleet session), the choice can be a ball: one device listens for a given pairing, and passing the ball is the holder dropping its link and its listening while the other starts. A connected pad answers no other call, so the holder has to let go; nobody can take it.
- With no path between them there is no ball, and the rule has to be one each device can apply alone (listening only while its person is present at it is the one already in section 3).

## 6. The right

GENESIS.md names a `gamepad` right with a held call answered on each report. Proposed:
- **Front only.** Reports go to the kist in front and to nobody else, as touch does. A kist behind hears nothing.
- **Declared, never asked** (as `puck` is). A pad's buttons are the person's own input aimed at what is in front of them; a question before a game reads a button would be a question with one answer. Question 1.
- **Not the `bluetooth` right.** A kist with `gamepad` never sees the radio, an address or another device; a kist with `bluetooth` (a low energy central today) gains nothing classic from this.
- The endpoint is the driver's own, stamped by the kernel with who calls, like `facets`.

## 7. What it costs the device

- **Air time.** WiFi and Bluetooth share the chip and its antenna time (BT.md "WiFi and Bluetooth share the chip"). An inquiry holds the radio for seconds and is run only while the Bluetooth page is open. A connected pad at 60 reports a second is small.
- **Listening.** Page scan costs a little power all the time a pairing is kept. Measured once it is built; a switch on the page if it shows on the battery.
- **No new timer of ours.** The link's supervision and the page's timeout are the controller's own; L2CAP's retransmission timer exists already.
- **Memory** grows with what is open, as the driver's heap does now.

## 8. Questions for the owner

0. Pairing by Just Works for input devices, said plainly on the page (section 3): accepted?
1. The `gamepad` right declared and never asked, front only (section 6), or asked once like the others?
2. The host address: the identity's alone (a pad follows the person to any of their devices, and two of them in range both answer it), or the identity's and the device's (a pad belongs to one device)?
3. Switch-type pads first and the generic descriptor reader after, or the generic reader first so keyboards and the shutter remote come with it?
4. Pairing the pad with komodo's Android for the capture of step 0: yours to do on the glass, or mine by the cable when komodo is back?
