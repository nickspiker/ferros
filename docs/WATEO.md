# Wāteo on ferros: the destination

Wāteo (wateo.net) is data-only service at cost, run by its members, tied to the person and not the SIM ("Claude memories/wateo_net.md", "Claude memories/mvno_data_only.md").
This document fixes where ferros is going with it, so what is built before real service exists does not have to be redesigned when it arrives (owner, 2026-11-13: "I just want to make sure we have the destination defined so we don't fuck something up now and we'll need to redesign it again when we hook up real service").

Each part says **Decided** (the owner's words), **Destination** (proposed, the shape everything now must fit), or **Open** (the owner's call).

## The requirement

**Decided** (owner, 2026-11-13): "We can't have Android devices using data, has to be ferros only. How do we make sure the community can flash ferros, then use their identity to pay for their service?"

So: Wāteo's data reaches a person only thru ferros, on a device they attested on, paid for by their identity.
Android on the same device, a SIM moved to another device, or a device nobody attested on gets nothing.

**Decided** (owner, 2026-11-17): "We definitely do not want any physical SIMs ever, that defeats the entire purpose of the device being the key."
So every Wāteo line is a profile downloaded into the device's own embedded eUICC; no card, no removable part, ever.

**Decided** (owner, 2026-11-17): "there should be no way for me to connect the alias usage and billing with the customer, that's the whole point."
So nobody running Wāteo, the owner included, can join what a line used or what was paid to the person behind it: not by policy, by construction.
Three things carry it: the gateways see keys made for Wāteo alone; paying buys credit signed blind; membership is proven blind.
Each is below, and wateo.net's Privacy page states it as the requirement the build must meet.

## The SIM opens the door; the identity is the key

**Destination.** Keeping Android away from the eUICC cannot be the lock.
Under Android the modem is Android's, and its eSIM manager can enable any profile on the chip; the hv can fence DMA but cannot make Android's telephony stack forget a profile.
So the lock is on the network side, where nothing on the device can lift it:

- **A Wāteo profile reaches one place only.** The sponsor carrier's APN for Wāteo profiles is private: it routes to Wāteo's gateways and nowhere else, with no internet, no DNS, no carrier services. Attaching with the profile gets a device an address that can reach the gateways, and nothing else.
- **Data flows only in a tunnel to a gateway.** ferros opens it after attest ("The connection" below). Its credential is **the person's Wāteo key**: derived by the kernel from the person key (FACETS.md "The alias"), as a kist's alias is but for the system's own use, so no kist ever holds it: `derive_key("ferros 2026-11-13 wateo v0", person key)`.
- **The device's key names the device; it proves nothing, and it is Wāteo's alone.** The tunnel also carries a **Wāteo device key**, for accounting (which device used what) and for cutting off a device reported taken: `derive_key("ferros 2026-11-17 wateo device v0", ira ‖ Wāteo key)`. Never the ira's own key: the ira is the device's one ID everywhere on ferros, so a gateway that saw it could match the line to that device wherever else the device shows it. Derived over the Wāteo key too, two people attesting on one device get two unrelated device keys, so the device cannot join them either. The ira is the device's one ID on ferros, a plate with no papers (owner, 2026-11-13: "on android, linux, mac and windows it's plate AND papers. ferros needs no papers as long as you keep android non rooted or hypervisored. ideally both"): its sources are chip identifiers that only the person's own rooted Android could scrape, which is the person harming themself. Against a stranger it holds while the bootloader is re-locked to the ferros key (the flasher's lock-prep, the person's own lock); unlocked, anyone holding the device boots their own image outside the hv and derives it. So nothing at the gateway rests on it.
- **What Android sees**: it can enable the profile and attach; without the person's Wāteo key no gateway opens a tunnel; no data passes and nothing is billed.
- **What a moved profile sees**: the same. A Wāteo profile on any device without the person's Wāteo key is a dead line.
- **What the person can do, deliberately** (owner, 2026-11-13: "I don't think we should restrict. If they want to hackjob android to get access to their own service, plus we can't really stop them without fucking up our open model"): a rooted Android of theirs that joins their fleet (approved on a fleet device) can open the person key and derive the Wāteo key, and use their service. That is the person's choice, paid by them; Wāteo does not try to tell ferros from anything else, which would need a vendor's hardware attestation.

The gateways see the Wāteo key and the Wāteo device key, never the handle, the handle proof, the identity key, the ira, or any kist's alias.

## The profile is a pool's; the service is the person's

**Destination.**
- Wāteo holds a pool of eSIM profiles with its sponsor carriers (a Hologram account today: Verizon, AT&T, T-Mobile; "Claude memories/wateo_net.md"). A profile belongs to no member.
- A ferros device takes a profile from the pool once, thru ferros's own SGP.22 client after attest (the one place web encodings are allowed ferros-side, "Claude memories/feedback_no_web_encodings.md"), and keeps it for the device's life.
- Whoever attests on that device is whose service it is: pick up any device of yours, attest, and you are online as you, billed to you. The profile never moves with the person; the keys do.
- **The first download needs another way in.** SGP.22 fetches a profile from the supplier's SM-DP+ over the internet, so the first join comes over WiFi (or any other link) once; after that the device keeps its profiles and needs nothing but the cell.
- **This rests on the supplier issuing SGP.22 downloadable profiles to a phone's eUICC** (consumer remote provisioning: an activation code, or an SM-DP+ address and matching ID, per profile). A supplier whose eSIMs live only on its own cards, or whose profiles it switches from its servers (SGP.02, SGP.32), does not fit: see W4.

### The carrier switch

The hui of 2026-11-11 settled that members pick their carrier (AT&T, Verizon or T-Mobile) and switch with a button.

**Destination.**
- The choice is a person setting (Verizon, AT&T, T-Mobile, or auto), kept in the identity space, so it follows the person to every device they attest on (settings flow identity to device: "Claude memories/settings_identity_to_device_only.md").
- The switch happens on the device, with no server at switch time, in one of two ways, by what the supplier's profiles are (W5):
  - one profile that attaches to all three networks: the switch is the modem's network selection pinned to that carrier's PLMNs, seconds, nothing downloaded;
  - one profile per carrier: all three downloaded once at join, and the switch is enabling one (SGP.22 ES10c), the modem refreshing the SIM and attaching again in tens of seconds, offline.
- The tunnel does not change with the carrier: it is keyed by the person, so the gateways see the same Wāteo key over any carrier; only the network under it changes.
- The cellular circle shows each carrier's live measures (signal, rate, loss: "Claude memories/link_measures_no_bars.md"), so the person sees what they switch to; "auto" may later choose by those same measures, from the modem's own reports, never polling.

## The connection

**Destination** (2026-11-17, owner: "Assume Wateo is just like another thing they bind to their identity, just like Photon").
No gateway asks a central server anything to forward a packet.

### The account

- Wāteo hangs off the identity the way a kist does: the Wāteo key above is its alias, derived from the person key, so every device of the person derives the same one.
- **No binding.** A kist's binding names the handle proof (FACETS.md "be you"), so a binding shown to Wāteo would hand it the person. The Wāteo key needs none: the ledger takes it because credit is spent under it, not because the fleet vouched for it.
- **The account is the Wāteo key's public half.** Wāteo's ledger knows that key and its standing (credit, limits), never the handle, the identity key, or any payment; it is unlinkable to every kist the person uses and to the person's membership.

### Standing travels as a ticket

- The ledger signs a short-lived **ticket**: this Wāteo key, valid until a time, this tier or limit.
- While the person is in good standing the device renews it in the background, before it lapses.
- **A gateway holds no account list**, only the ledger's public key: it checks a ticket's signature and expiry locally, so any number of gateways at any number of places behave alike.
- **Cut-off**: when credit runs out the ledger stops renewing and tickets lapse on their own. For a cut-off at once (abuse, a device reported taken) the ledger pushes a short revocation list to every gateway: a push, never a poll.

### A tunnel

1. The device sends a hello carrying its ticket.
2. It proves it holds the Wāteo key by signing the gateway's challenge.
3. Both derive the session's keys from a hybrid exchange: X25519 and a post-quantum KEM.
4. Packets flow sealed with XChaCha20-Poly1305.

The gateway learns the Wāteo key and the Wāteo device key, and nothing else.

### Many gateways, always connected

- The device holds a short list of gateways (those the private APN reaches) and the ledger's key.
- It keeps one tunnel up and a warm standby to a second gateway, kept alive cheaply; when the first dies it moves within a round trip.
- Each gateway hands out a **resumption ticket**, so a move to another gateway, or a return after the radio dropped, needs no full handshake.
- A gateway keeps only its live sessions; accounts live in the tickets.

### Metering

**Decided** (owner, 2026-12-02: "who did you think was going to keep the meter? I figure that's basically the point of hologram"): the sponsor's per-SIM count is the meter of record.
It is what the sponsor bills Wāteo on, so billing members from the same number is at cost by definition.

- The ledger knows which SIM a Wāteo key holds (it handed the key its activation code), reads the sponsor's usage per SIM once a period, and debits the key's credit: credit in, the sponsor's usage out.
- **The cutoff is the sponsor's usage limit, set to the credit**: whenever credit changes, the ledger sets the SIM's limit to the bytes that credit buys at cost, and the network pauses the SIM when it is spent. Every path pays, the tunnel or the raw line.
- **A gateway counts nothing and signs nothing**: it checks a ticket, opens a tunnel, forwards, and keeps no record of where packets went or when, per key or at all.
- The device shows its own use live from the modem's counters; nothing polls the sponsor's API.
- The ticket still gates the tunnel (the locate device tunnel, and a private APN once a sponsor gives one), but it is no longer what stops a non-payer.
- A disagreement with the sponsor's count is a conversation, not a protocol: no co-signed receipts.

### The frames

**Decided** (owner, 2026-11-17): "the VSF rule doesn't apply to framing, in fact, if it's encrypted there's no need to frame since the chance of getting a shitttonnnn of 0's or 1's in a row is basically impossible when crypted, thus send it as lean and mean as you can. VSF is for the full meal deal once it comes out the other side fully assembled."
So:
- **The control plane is VSF**: the hello, tickets, resumption tickets, receipts, revocations, each a complete VSF file once assembled.
- **The data plane is lean**: a tunneled packet goes as the least the receiver needs to open it (a counter for the nonce and the replay window, the ciphertext, the tag), nothing more.

## Where the gateways sit

**Destination.**
- A phone's data does not leave at the nearest tower: the carrier tunnels it to a packet gateway in the mobile core (the P-GW or UPF, the anchor), and with a supplier like Hologram that anchor is in the supplier's core. Only there does the private APN hand traffic to Wāteo.
- So the route is decided by where the supplier's anchors are, not by where Wāteo's gateways are: Wāteo's gateways sit beside the supplier's breakout points, joined by a private link (IPsec, or a cloud interconnect where the supplier offers one), two or more at each for failover.
- A gateway elsewhere shortens nothing: the traffic has already passed the supplier's anchor.
- **Egress costs**: cloud providers charge for traffic leaving their network, a cost of the same order as the data itself and doubled when traffic comes in and goes out again. A colocated machine with flat-rate bandwidth beside the breakout point, or a provider with cheap egress, is to be priced against a cloud (W6).

## Membership and paying

**Decided** (owner, 2026-11-09): no dollars; payment in crypto; fiat holders swap thru an onboarding provider.

**Destination.** Two sides that never touch: the **line** (the Wāteo key, its credit, its use) and the **member** (a person on the roll, vouched by name, one vote).
Every crossing between them is a blind signature (Chaum, 1982): the signer signs what it cannot see, the holder unblinds it, and when it comes back the signer can check its own signature but cannot tell which signing it came from.

**Decided** (owner, 2026-12-02, "Deal"): a credit note is denominated in **bytes**, never in any currency; Wāteo is a **merchant** that receives payment for its own service to its own keys, converts it the same day, holds no float and never converts for anyone; the rails Wāteo receives on are **bitcoin, USDC and Litecoin**, and anything else reaches one of those by a swap on the member's side, signed by the member's own wallet.
Why those three: bitcoin is the point (nobody's issuance, the one supply rule tested against its own users); Litecoin is the fixed-supply rail a month can be paid with (a cent a transaction, listed for over a decade); USDC is the easy door for someone arriving from a card thru an on-ramp, a payment and never a holding.
Why not a committee coin as a rail (SOL, ADA, XRP, ETH): a stake-weighted or foundation vote can change their issuance, which is the dollar's problem without the dollar's stability; they are accepted by swap, not built on.
Why USDC at all, against the 2026-11-19 line that an issuer can freeze it: the cost Wāteo settles is set in dollars by the sponsor, so for the minutes between a member paying and Wāteo converting a dollar token is the honest unit, and pricing in a volatile coin would hand members exchange risk on a service whose cost does not move.
Circle can blacklist one address (it does, on sanctions and court orders, to the illicit address, never a merchant paid from it), an exchange can hold a deposit (the common case, not coin-specific), the peg has slipped once (March 2023, a weekend) and the whole supply could be paused by order (never done, the same order of event as a bank account seized): each is answered by holding nothing at rest, so the exposure is one payment or one day, and by the prepaid period at the sponsor, so service never stops.
The alternative, members paying in a volatile coin for a service priced in dollars, is a far likelier loss.

**Paying buys credit blind.**
- The ferros settings page asks the ledger for a **one-time receive address** on the rail the member picks (one address per payment, so nothing joins payments and no memo is needed) and shows no invoice amount: the member sends what they like.
- When it lands the ledger sweeps it to Wāteo's exchange account the same day, converts it, and the bytes credited are exactly what the conversion realised divided by the sponsor's rate: no quote window, no shortfall, the published ledger shows the realised figure.
- Against that payment the device presents a batch of credit notes of fixed sizes in bytes, each a fresh random serial, and blinds them; the ledger signs the blinded notes; the device unblinds them.
- The notes are kept sealed in the identity space (IDENTITY-SPACE.md), so any of the person's devices can spend them and a lost device loses none.
- The device spends notes under the Wāteo key when its credit runs low: the ledger checks its own signature, checks the serial against the spent list, adds it there, and credits the Wāteo key. Tickets renew while credit holds, and receipts debit it at cost.
- So the ledger sees a payment, and separately a spend, and cannot join them. Fixed sizes keep an amount from joining them; spending when credit runs low, not when the payment lands, keeps the time from joining them.

**Membership is proven blind.**
- **The member key**: `derive_key("ferros 2026-11-17 wateo member v0", person key)`, another alias of the person key, unrelated to the Wāteo key.
- **Membership** is a record in the person's identity space, signed by Wāteo's association (the DUNA, once formed: "Claude memories/fgtw_duna_runanga.md"), naming the member key and the two members who vouched. It never names a Wāteo key, a Wāteo device key, or a device.
- **Served 30 days** (the patron rule): each period a Wāteo key's credit was debited, the ledger signs one blinded **served** note for it. The person unblinds it and shows it to the roll under the member key: the roll learns that this member paid for service, not which line is theirs.
- **Ballots**: for each vote the roll signs one blinded ballot per member; ballots are cast unblinded over any path, and counted in public. Who cast which ballot is not knowable.
- The roll holds the member key and who vouched; it never learns the handle. Vouchers know the person (that is what vouching is), but nothing they sign names a line.

**Joining**, invite only for now: an existing member's sponsorship and a first payment, done in a ferros settings page (the system's, never a kist's), never on a website.
The invite is blind too: the roll signs a blinded invite for the sponsoring member (counting them against that member), the sponsor hands it over by Photon, and the newcomer spends it under their new Wāteo key with their first credit. The ledger learns that a good invite was spent, not whose.

**Decided** (owner, 2026-12-29: "Def attested before provision. Credit must occur first too. I don't want every flash to pull a eSIM"): the order on a device is attest, then credit, then the profile.
- A profile is downloaded only for a person attested on that device, and only once that person's Wāteo key holds credit.
- A flash, a wipe or a first start downloads nothing: a profile costs the pool money each, and a device with no attested person and no credit has no claim on one.
- So the bootstrap needs another way to the ledger for its first steps (WiFi), and the move to cellular comes after the profile.
- Open beside it: what happens to a profile already on a chip when the device is flashed again (kept and found, or released), and whether an idle profile is released after unpaid periods (owner, the same day, as the Wāteo session passed it on: not decided).

**What is left outside**: the supplier sees the eUICC's EID when a profile downloads, and the network sees where that chip is; an exchange that knows the payer knows they paid Wāteo. wateo.net's Privacy page lists these as the gaps Wāteo cannot close.

**The price is three published lines, never one percent** (owner, 2026-12-02): data at the sponsor's rate, pass-thru, nothing on top; a per-line share of the fixed costs (the sponsor's per-SIM fee, the gateway machines, the bank, the filings), last period's spend divided by active lines, recomputed every period; and leakage (overshoot past limits, the lapsed line's slack, chain fees on sweeps, a dead profile), the one true percentage, starting at 1/16 of the data charge and re-set each period to what the ledger measured.
A single percent would hide the fixed share in the data rate, so heavy users subsidise light ones and nobody can see what the service costs to run.
Pay for the people who build and run it is a fourth line of its own, on the ledger and voted on; how it is set waits on the legal work.

**Money's edges, settled (was W7; owner, 2026-12-02).**
- Wāteo is a merchant: it receives payment for its own service, so it needs no money-transmitter licence; the moment it took a card or a coin and handed back another asset, or held funds toward a purchase, it would be an exchange, licensed or not. It never does.
- The member turns dollars into coin on their own: their exchange, a friend for cash, or an on-ramp whose merchant of record and KYC are the on-ramp's. ferros shows the address; the on-ramp is a web widget, so if Wāteo offers one it lives on wateo.net, never on the device (web encodings stay off ferros; "Claude memories/feedback_no_web_encodings.md").
- Same-day: receive to own keys, sweep at once, convert at once (USDC to dollars is free at the exchange; coin spreads are a fraction of a percent), bank daily; the sponsor's card is paid from the bank, one period ahead, so the day or three the bank takes never matters and a frozen anything costs one day of receipts and no service.
- Nothing sits anywhere: no float at the exchange (its balance is an IOU from the exchange, not money), no coin held for a spread, nothing on a processor, and no on-chain escrow holding months of members' coin, which would be the largest freezable pile we could build; transparency is the published ledger, not funds on a chain.
- Two exchanges, Coinbase and Kraken, so a hold at one moves the sweep to the other; a plain bank account; and a charge card billed monthly from the bank if the sponsor's charge wants a card, so any float runs toward Wāteo, never from it.
- Tax: a coin received as revenue at its value that day and converted the same day is a gain of zero on every rail; the member's side is theirs (a USDC payment is a dollar for a dollar; a bitcoin or Litecoin payment is a disposition on their own basis), and Wāteo can send nobody a form because it does not know who paid, which the site says plainly.
- No chargebacks: Wāteo takes no cards, so card money's 120-day dispute window never touches its books and the balance is exact.

**Android on the line** (owner, 2026-12-02: "we advise against it but you can").
No SIM PIN (owner, 2026-12-14: "PIN needs to go, yes. that's a terrible design."; of its three wrong guesses, "that can lock me out!"). A SIM's PIN1 is four to eight decimal digits whose only strength is the card's own count of wrong tries, three and then ten of the PUK before the profile is dead for good, so the one person it could harm is the owner, by anyone holding the device under Android. ferros sets none and enters none.
Android on the same device can therefore attach on the Wāteo profile and use the raw line: its own credit, metered by the usage limit the same as the tunnel, and its privacy lost there (the raw line has no tunnel, so the sponsor and the carrier see every destination). Wāteo loses nothing by it.
Two locks: the limit pauses whatever attaches once the credit is spent, and a private APN, if a sponsor ever gives one, makes the raw line worthless. The sponsor's API (below) has nothing else to set on its side: no binding of a SIM to a device, no rule on destinations, and Android and ferros on one device show the network one IMEI.
Proposed, not decided: the ledger compares the sponsor's count for a SIM with what the gateway carried thru the tunnel, and bytes the sponsor counted that the gateway did not are raw-line use, answered by a pause; in arrears, with the same leak as the limit's.

**Renewing from the line** (2026-12-02).
At credit lapse the ledger does not pause the SIM: it sets the usage limit to current usage plus a small allowance, about a megabyte, and ferros's `ip` routes a lapsed line to the ledger only, so a note spend (kilobytes) renews the line with no WiFi; anyone burning the allowance on the raw line is paused by the network.
Pause proper is for abuse and a device reported taken.
Members are told a lapsed line still reaches Wāteo to renew; the size of the allowance is not advertised.
The limit is enforced from the carrier's usage records, which arrive in chunks, so a fast line can overrun a limit by some megabytes before the pause lands; those bytes are leakage, measured and published, not chased.
Whether a limit can be set below current usage, and the pause latency, are to be measured on the Pro's test profile before the ledger is written around them.

## While locked

**Decided** (2026-11-04, "Claude memories/radios_at_attest_gps_locked.md"): radios come up at attest; while locked only the signed locate may act on radio input, and LTE carries the locate's answer.

**Destination.** A locked device has no person key in the kernel, so it cannot open a person's tunnel.
The gateways take a second, narrow kind: a **device tunnel**, which reaches only fgtw.org's locate responder and nothing else, debited to the Wāteo key that signed its locate key (below). Nothing names the device to the roll, and no membership pays for a line.
It cannot be opened with the ira key: anything that regenerates the ira could then open it and answer a locate with a false place.
Instead, at each attest ferros derives a **locate key** from the wairua (fresh each power-on, in registers only) and has the person's Wāteo key sign it, valid until the device next loses power; the ledger issues a narrow ticket for it (the locate responder only), and while locked the device tunnel opens with that key and ticket alone.
The trade: a device power-cycled while locked cannot answer a locate until its person attests again; a false place is worse than none.
The one join left is time: the gateway knows when a Wāteo key's device tunnel spoke, and the locate responder knows which device answered when. The gateway keeps no times (Metering above), and the two must never pool what they see live.
That keeps locate working on Wāteo without letting a locked device, or Android, use the line.

## Getting the community onto ferros

**Destination** (the flasher, "Claude memories/ferros_flasher_tool.md"):
0. A host tool unlocks the bootloader, flashes ferros signed with the ferros commons key, writes the gate, and prepares the re-lock; the re-lock itself is the person's own act ("Claude memories/feedback_lock_prep_not_lock.md").
1. First boot: mint or attest an identity. Android stays off unless the person turns it on after attest (ANDROID-behind-attestation, "Claude memories/android_behind_attestation.md").
2. Join Wāteo on the device, over WiFi the first time: the profile downloads, the tunnel opens, data flows.

Which devices the community can use is which devices can be unlocked, flashed and re-locked: Pixels today.

## The haul (owner, 2026-12-31)

**Decided.** What a person holds is called a **haul**, and no longer a credit note ("Cool. haul it is!"): a share of carriage, the word the network itself uses (backhaul, long haul), with no sense of money in it. The older sections of this document still say note, and mean it.
- **One haul is a gibibyte carried at the base rate.** The three sizes stay (an eighth of a haul, one, eight).
- **A haul never expires** ("No, never expire, that very bad").
- **A factor a carrier, applied at use.** Carriers cost differently, and markets abroad more so. There is one kind of haul, and the gateway counts each byte carried at the factor of the network it rode (the owner's example: Verizon 1.3, AT&T 0.9). No haul is bought for one carrier. The table is published; until the sponsor quotes a carrier apart from the others it is one line.
- **A haul can be sent once.** A haul bought may be sent to another member or spent; a haul received may only be spent. The invite's starter haul is this. The signers hold it without knowing anyone: bought and received hauls are signed under different keys, and a received one is never signed anew for another holder. This replaces W11's free hand-on, which stays open as its own question.
- **A daily limit on claims, and no limit on what is received** (the same day, replacing "no cap"): a claim releases hauls up to a set amount a day; the rest stays owed to the same claim key and is published.
- **A payment over a threshold is held whole**: unsold, uncredited, published. The claim key alone speaks for it: its holder takes it as hauls over time, or asks for it back. A return goes only to where the payment came from, less the network's fee, by two custodians' hands, and never to an address the claimant names: a shop refunds to the card that paid. No figure is set for the threshold or the daily limit until the sponsor's rate is known.
- **USDC alone to start** (owner, 2026-12-31, after a round table: "USDC is confirmed to start"; in the Wāteo session the same day: "No Bitcoin, no Litecoin"). This replaces the three rails of 2026-12-02 wherever this document still names them: a payment is USDC to an address the exchange made, or a card that ends in USDC in the person's own wallet. No custodian holds a key that receives or moves coin, and there is no node and no sweep. The exchange's written yes to members paying into a business account is the condition for taking any money. The owner's own words on the cost stand beside it ("Ideally we not use USDAnything but we don't have a choice at the moment"): the door is one a company can shut, so the rail stays a value in the code and never a constant.
- **No invite beyond the hui until counsel has answered** (owner, the same day: "still no legal approval for actual invites beyond the hui, of course").

**Proposed, not decided:** the cheapest carrier is factor 1; a line left on "auto" is charged at a factor of its own, since the gateway cannot bill on a device's word for which network it is on; a price rise is never announced ahead.

**Open, for the sponsor and the ledger's specification:** how the gateway knows the network a line is on when the person pins a carrier (the sponsor holds a line to named networks by a data plan, changed by its API, which names the SIM; the ledger keeps no key to SIM table).

**For counsel, all of it:** a unit of service with a factor at use, sent once, never redeemed for money, never expiring. And: a return of an overpayment to its origin, a sanctioned origin, a held payment as customer funds, the daily limit's size.

## Rules for what is built before real service

These are what today's code must not break, so real service slots in:
- **No physical SIM in any Wāteo path.**
- **No data path that bypasses the tunnel once a Wāteo profile is active.** The modem driver and `ip` may use a carrier's open APN for a person's own SIM (bring your own SIM stays: README "Connectivity"), but a Wāteo profile's traffic goes only to the gateways.
- **Nothing keys service to the SIM, the ICCID, the IMEI or the EID.** Service is the person's keys; the profile is a pool's.
- **Nothing joins the line to the person.** Nothing ferros sends Wāteo's gateways or ledger carries the handle, the handle proof, a binding, the identity key, the ira, the member key or any kist's alias; every crossing between the line and the member is blind.
- **The modem stays ferros's.** Android runs only after a ferros attest (the gate's rule); nothing on ferros hands Android a Wāteo credential or the Wāteo key.
- **Nothing of a Hologram account (logins, ICCIDs, IMEIs, EIDs, the organisation) goes in the repo.**
- **No dollars anywhere**, in code, docs or pages: a credit note is bytes; the only dollar is the sponsor's bill, paid from Wāteo's bank.
- **Wāteo holds nothing**: no float, no one's keys, no conversion for anyone, no card.

## What to build, in order

0. The person key and the kernel's derivation (FACETS.md; built, on the Pro since 2026-11-16); the Wāteo key, the Wāteo device key and the member key beside the kist alias, for the system only, with no binding.
1. **Reaching the eUICC**: the SGP.22 client speaks to the eSIM chip thru the modem's SIM interface (logical channels, APDUs), over the Samsung modem's closed protocol. This is ferros's own biggest unknown in the whole path, and it comes first.
2. The SGP.22 client: profile download, enable, disable, delete; profiles kept per device. The device holds the chip's half only, and a relay holds the server's half ("Step 2's shape", below).
3. The modem driver taking its APN and network selection from the active profile and the person's carrier setting (today: the pack and the settings by the line, a short table of our own, "Step 3" below; the pool's access point name and the person's carrier setting are still to come).
4. The tunnel in `ip`: the handshake, the ticket, the standby and resumption, lean data frames, the person tunnel and the device tunnel, the ledger-only path for a lapsed ticket, and the rule that a Wāteo profile's traffic goes nowhere else.
5. **The wallet, the identity's and not Wāteo's**: bitcoin, Litecoin and USDC keys derived from the person key (domain-separated, one per chain, no seed phrase anywhere; the chain's address is the key), signing after attest, state in the identity space; Wāteo is its first customer, Photon payments the next.
6. The Wāteo page in settings, with the carrier choice and the three rails; credit notes in bytes made, blinded, unblinded, kept in the identity space and spent; the membership record (IDENTITY-SPACE.md), served notes, invites and ballots on the person's side.
7. Wāteo's side, not ferros's: the ledger (one-time addresses and the chain watchers, the same-day sweep and conversion, blind signing of credit and served notes, the spent list, tickets, the sponsor's usage read and the limit set to credit, the revocation push, the published ledger), the gateways, the roll (memberships, blind invites and ballots), the sponsor adapter (claim, pause, live, limit, usage), the exchange and bank accounts in Wāteo's own name, the association's signing.
   The sponsor-side measurements first: limit below usage, pause latency and overrun on the test profile, and whether a paused SIM still reaches anything.

## Step 1, measured (2026-12-02): how the modem carries an APDU to the eUICC

Captured on the Pro under Android (tools/esim-capture.sh: kprobes on cpif `txq_write` and `pass_skb_to_demux`, the radio log beside them) while Android's LPA downloaded Hologram's first profile, enabled it, and switched it off and on. The captures carry the EID and the ICCID and stay under /mnt/Harbor/Android/husky/esim-capture-2026-12-02*/; nothing of them is here but the shapes.

The eUICC is reached thru the same SIT messages ferros's modem driver already speaks (payloads/modem/src/modem.rs `sit_request`, the FMT channel), three of them new to ferros. Every multi-byte number below is little-endian, as the rest of SIT's.

- **SIT_SIM_OPEN_CHANNEL, id G#0247.** Request: `[u32 0][u8 aid length][the AID]`, the ISD-R's AID for ES10 (`A0000005591010FFFFFFFF8900000100`, 16 bytes). Response: `[u32 error, 0][u32 channel][u8 sw1][u8 sw2][u16 length][the select response]`: the channel the chip opened (1 on the Pro, the physical SIM being channel 0), 90 00, and 108 bytes of FCP (`6F 6A 84 10 ...` naming the AID back).
- **SIT_SIM_TRANSMIT_APDU_CHANNEL, id G#020F.** Request: `[u32 channel][u32 cla][u32 ins][u32 p1][u32 p2][u32 p3][u16 length][the data]`; the LPA sends cla G#81 (the channel in the class byte), ins G#E2 (STORE DATA), p1 G#91 for a command that fits one APDU and G#11 for each chunk but the last of one that does not, p2 the chunk's number, p3 the chunk's length (255 for a full one). Response: `[u32 error, 0][u8 sw1][u8 sw2][u16 length][the data]`: the chip's answer in full, which Android's own log redacts (`Payload: *******`), so the trace is the only place the eUICC's replies were read.
- **SIT_SIM_CLOSE_CHANNEL, id G#020E.** Request: `[u32 channel]`. Response: `[u32 error, 0]`.
- **Unsolicited G#0303** after a profile's enable or disable: a proactive SIM command, REFRESH (`D0 09 81 03 01 01 09 82 02 81 82`), which is the chip telling the modem the SIM changed under it; Android's RIL answers it and the modem re-reads the SIM and attaches again.

Every ES10 command rides one open, one or more transmits, one close: the LPA opens the channel afresh for each command (55 opens for a download and a switch), which ferros need not copy. The commands seen, by their first tag: GetEuiccChallenge BF2E, GetEuiccInfo1 BF20, PrepareDownload BF38 (chunked), LoadBoundProfilePackage BF36 and its chunks (the bulk of a download, about 5 KB on the chip's side in 255-byte chunks), ProfileInfoList BF2D, ListNotification BF28, RetrieveNotification BF2B, RemoveNotification BF30, EnableProfile BF31, DisableProfile BF32. All answered 90 00.

**Built and run on the Pro 2026-12-14** (payloads/modem modem.rs, "The eUICC"): the modem driver's `rmnet` op G#12 (the first stack, RIL channel 245) or G#13 (the second, 246) takes one ES10 command, opens a channel on the ISD-R, sends the command in STORE DATA APDUs of at most 255 bytes, closes the channel and answers [0][sw1][sw2][the chip's answer], or one status byte; one command at a time, each message given 2^3 s. `rmnetctl` with the input `13BF2000` asks GetEuiccInfo1 from the cable (its answer names the chip's specification version and its certificate issuers, nothing of the device). The driver logs nothing of a command or an answer; `rmnetctl` prints the chip's answer whole since 2026-12-27 (the owner: identifiers may be shown on his machine and in the device's log, never committed).
**Measured on the Pro, boot 151, under ferros with no Android running:** on the second stack (246, the one registered for packet service) the open, one transmit and the close all answered, and GetEuiccInfo1 came back whole: 56 bytes, status 90 00, the chip saying SGP.22 version 2.4.0. On the first stack (245) the same open is refused with CP error 11 and no channel, every time (three tries). So under ferros the chip is reached on 246, where Android's LPA in the capture spoke on 245: which stack holds the eUICC's port is the CP's mapping at its start, not a constant, and step 2's client names the stack that answers. The driver also asks a stack's SIM status again when the CP says it changed (G#0210) and on a refused open.
The capture read again for it corrects three things above: the request's leading `[u32 0]` and the response's `[u32 error]` are the RCM header's own last bytes (a token u32 and two zero bytes going out; a token and a u16 error coming back, six opens in the capture answered error 17 and were asked again), so OPEN's parameters are `[aid length][the AID][0]` and its response's begin at the channel; TRANSMIT's data is followed by as many zero bytes again (38 + 2 × p3 bytes on all 14 captured); and every one of the three went on RIL channel 245, the first stack's.

What this settles for the build order above: step 1 is three messages in the modem driver and a reply reader; step 2, the SGP.22 client, can be written against SGP.22's ES10 ASN.1 alone, with the two Hologram codes left for its first download. What it does not settle: whether a code can download a second time (the test profile stays on the chip, enabled), and the data path, which needs the APN `hologram` set in the modem's data profile (the dashboard showed the line Connected on Verizon LTE with a session open and no bytes passed).

## Step 2's reference, measured (2026-12-27): a download, a port move and two carriers

Captured on husky under stock Android (CP1A.260505.005) with Hologram's first test profile; the radio logs carry the ICCID and stay under /mnt/Harbor/Android/husky/esim-capture-2026-12-27*/.
Android's log holds every command sent to the chip and redacts every answer, and nothing of the exchange with the server; the answers are in the capture of 2026-12-02.

- **A code downloads a second time on the same chip.** The profile was deleted and the same activation code scanned again five minutes later: Hologram's SM-DP+ (consumer.rsp.world) authenticated, sent the profile's details in 2 s, and the chip had it installed 12 s after the person confirmed (prepare 2 s, the bound package about 6 kB in 24 chunks, 10.5 s on the chip).
  Whether another chip may redeem a code already used is not tried.
- **The chip keeps a notification until the server takes it.** The delete's notice failed its first two sends ("service-side error"), went out four minutes later with the next command, and only then was removed from the chip; the client must list, send and remove them the same way.
- **A profile is enabled on a port, and the port decides the stack and the IMEI.** The profile was found enabled on port 1 (most likely left so by the work of 2026-12-02 to 2026-12-14; not traced), and Android, with only port 0 mapped, could neither disable nor delete it ("UiccPort is null", nothing sent to the chip).
  Switching it on moved it to port 0, which on husky feeds the second stack, and the supplier's record showed the line's IMEI change from the device's first to its second.
  So the client names the port in every enable and disable, powers a port before using it, never leaves a profile enabled on a port it does not use, and keeps a line on one port so its IMEI holds (owner, 2026-12-27: "Should keep it stable, agreed.").
- **The access point name is `hologram`, always sent.** Android's own data profile for the line's network code (240 42) has an empty name.
  T-Mobile gave that a data session in under a second; Verizon registered the line and refused every session, 13 of 13 across two visits, with cause G#37 (multiple connections to the same PDN not allowed), and gave one in 74 ms once the name was `hologram` (the modem then attaches with it too).
  The supplier was told (the owner's note to Hologram, 2026-12-27).
- **Left to itself the modem chose the network that refused it.** On automatic selection the line went to Verizon after the second download and stayed; the person's hand moved it to T-Mobile in 9 s.
  Android's retry gap had grown to three and a half minutes on Verizon's refusals and it carried that gap over to T-Mobile, which then answered its first request at once: after a change of network the earlier failures say nothing, and step 3 asks at once.
- **The line is a roaming subscriber on every network here**, so a roaming switch that is off by default means no data and no word why; Android's was, and a session came up the moment it was turned on.
  How ferros shows and sets that is the owner's to say.

komodo could give none of this: its eUICC hangs on `AuthenticateServer` and its CP falls while that chip is alive (docs/oracle/MODEM-BOOT-RECON.md, "The fall is this unit's eUICC"), and the unit goes back to its seller.
The replacement, once unlocked and wiped, stalls at the same step under ferros and under its own Android, where that Android had downloaded to the same chip the day before: a known fault of the model's eUICC, not ferros's and not one unit's (MODEM-BOOT-RECON.md, "The replacement's chip stalls on AuthenticateServer under ferros").

## Step 2's shape (owner, 2026-12-27): the device speaks to the chip, a relay speaks to the server

The profile server speaks TLS and JSON with base64 fields, and its certificate is signed by the GSMA's root, not by any public web authority (measured on Hologram's, 2026-12-27: TLS 1.2, a P-256 certificate).
None of that protects the profile.
The chip holds the GSMA root and checks the server's signature itself, and the profile is sealed to that one chip, so whatever carries the conversation can neither read, forge nor change it.
TLS hides the activation code and the chip's id on the way, and it is the door the server insists on.

So the client is in two halves.
- **The device's half** is the chip conversation: the commands to the eUICC and its answers, typed values over ferros's own transport, no TLS, no JSON, no base64.
- **The relay's half** is the server conversation: TLS trusting the GSMA root alone, the JSON, the base64, each of the chip's answers passed up and each of the server's passed down.

The relay is the pool's server, which exists anyway: Wāteo buys the profiles and hands a code to a device, so it already knows what TLS would hide (the owner: "it costs what we are already paying").
Of where it runs and what it speaks, the owner: "Either one is fine by me. if we need to TLS or json some shit because that's what they want, so be it."
The first version's relay is the development machine over the cable.

The read-only part ran under ferros on husky 2026-12-27, on the second stack (op G#13) after a cold start: the chip gave its id (ES10c GetEID, `BF3E035C015A`), its profile list (`BF2D00`: the one profile Android had downloaded that afternoon, enabled, an operational profile, its name and its provider's as Android showed them) and its pending notifications (`BF2800`: none), each with status G#9000.

The switch ran the same evening, with Android's own two commands (read from its log of that afternoon): DisableProfile `BF32 11 A0 0C 5A 0A <the ICCID> 81 01 FF` and EnableProfile `BF31` with the same body, the profile named by its ICCID, the refresh flag set, and no port named.
Each answered result 0; after the disable the stack's SIM status fell to no applications and the list showed the profile disabled, with the chip still answering on that stack; after the enable the application was back on the same stack about 1.3 s later, so the port, and with it the IMEI, did not move.
The chip then held two notifications for the profile's server, one for each change (sequence numbers G#2F and G#30); they wait for the relay.

The relay's first piece is tools/esim-relay, and it delivered both the same evening: `notices` lists what the chip holds, `deliver` sends each to its server (ES9+ HandleNotification, the notification whole in base64 in one JSON field) and removes it from the chip once the server has taken it.
Hologram's server answered 204 to each over TLS by rustls with one certificate in the trust store, the GSMA's RSP2 Root CI1 (kept in the tool as published, 589 bytes of X.509; the tool first checks that the chip itself names that root's key among the issuers it verifies servers by), and the chip's list was empty after.
The chip's pending list is a RIL message of about 2.5 kB, longer than one frame of the modem's link: the driver joins such a message's frames since that evening.
The relay reads the chip's answers from the device's console, which is a scaffold; the device's half becomes a process of its own with a typed reply.

**A profile downloaded and installed under ferros, 2026-12-27 night (husky):** `esim-relay download <the code's file> --tac <the model's type allocation code>`, a second Hologram code beside the profile already there.
- The order is SGP.22's: the chip's challenge and EuiccInfo1 to the server (InitiateAuthentication), the server's four signed parts and this device's context to the chip (AuthenticateServer), the chip's signed answer to the server (AuthenticateClient, which names the profile offered), the server's second signed part to the chip (PrepareDownload), the chip's answer back for the sealed package (GetBoundProfilePackage, 6354 bytes), then the package to the chip in twelve pieces, the last answered with the installation's result. The install's notification was delivered and removed after.
- The context the chip signs holds the matching id from the code, the model's type allocation code and its radio capabilities as Android declared them; the IMEI, which Android also sent, is optional and is left out.
- **One channel for the whole conversation.** The modem driver opened and closed a channel around every command; a download's commands build on each other, and Android's client held one channel open thru all of them. The driver's ops G#14 and G#15 are G#12 and G#13 with the channel kept open after, G#16 and G#17 close it. Not measured: whether the chip would have kept the session across a closed channel.
- **A broken download is run again.** The first run stopped at the ninth piece: the relay never saw an answer the chip had given (the device's log has it), cause not found; the relay now waits by the clock and counts console reads that come back empty. The same code, run again from the start minutes later, was authenticated, sealed and installed whole; the chip had kept nothing of the first.
- The new profile is installed and disabled; the profile that was enabled still is.

What a relay can do: refuse, learn the chip's id, and spend a code on another chip first, which is why a relay is the person's own machine or Wāteo's and never a stranger's.
What this gives up: a device alone, holding a code from another carrier with no relay in reach, cannot download.

Unchecked: whether a Cloudflare worker's outbound connection can be made to trust one root outside the public web list; if not, the relay runs TLS itself over a plain socket, or runs elsewhere.

## Step 3 (2026-12-27 night): a line's settings chosen by the driver, the Hologram line registered and carrying traffic

The modem driver is Verizon's by constants: the carrier manifest it hands the CP, the profile table, the attach APN and the data APN (payloads/modem modem.rs).
With the Hologram profile enabled and those constants, the data stack stays unregistered (registration state 0, technology code G#E).

**How Android chooses the carrier's pack.** The vendor partition's `firmware/carrierconfig/cfg.db` is an SQLite file: `carrier_info` (3064 rows: a carrier id by network code, IMSI prefix, service provider name, group ids), `iin` (24 rows: a carrier id by ICCID prefix, Verizon's among them), `confmap` (417 rows: a carrier id to its manifest) and `regional_fallback` (one row, to carrier 0).
The profile's network code has one row there, for another reseller and only with that reseller's group id; with no row matching, the fallback is carrier 0, named `wildcard`, whose manifest is `d36514226404a9178743f955dc647267b55bdee8`. Android's own log shows the line with carrier id -1, which fits.
The file was read from a copy of the vendor partition taken over the cable under ferros (`ferros-bridge part read`, 800 MB in 41 s; the partition found in `super`'s own table), kept outside the repo.

**Tried by hand, not kept:** the driver built with the wildcard manifest, one profile (`hologram`, default and attach, both families, roaming both) and `hologram` as the attach and data APN.
The CP loaded the wildcard pack (its own log: "Confpack wildcard, stack[1]"), read that manifest and the `WILDCARD` capability file, and still did not register (state 0, technology code 3) in the two minutes watched, signal reports coming all the while.
So the pack and the APN are not the whole difference.
What Android sends the CP for this line is not known: its log does not carry the vendor RIL's messages. The way to know is the method that found the capability-file fault in October: a capture of the CP link under Android with root.

**Captured, and the line is up under ferros (same night).** husky's Android has had root since 2026-12-11 (I had not tried `su`; the owner said it was there). The link's frames were traced (tools/esim-trace.sh) across a restart of Android's RIL daemon with the Hologram profile enabled, and the data stack's requests read out. What Android sends for this line and the driver did not:
- **The attach APN, as its own message.** SIT_SET_INITIAL_ATTACH_APN naming `hologram`, type default, both families at home and roaming, its first two parameter bytes G#10 and G#0E. For Verizon's line Android never sends this message (the attach rides in the profile table, on the IMS profile's type), so the driver never sent it either.
- **Three profiles**, each unnumbered, both families at home and roaming, no network bitmap, no limits: `hologram` (default and HIPRI), `ims` (IMS), `sos` (emergency).
- **The allowed networks G#3FE**, without the bit the driver sets for Verizon (G#403FE).
- Also sent and not tried: a message carrying the profile's network code (G#090D, `24042#`), and others of the daemon's start not read yet.

The driver built by hand with those three, the wildcard manifest, and `hologram` for the data call: registered as a roamer 5.4 s after its setup began (state 5), the data call up at once (IPv4, MTU 1500).
**In the tree, and traffic over the call (owner, 2026-12-27: no SQLite reader; the shape below).** The driver chooses a line's settings when the CP names the SIM (its G#4602 indication, which carries the ICCID):
- **The default is the pack `wildcard`** for any line, as Android's own fallback.
- **A short table of our own for the exceptions, by the ICCID's first digits.** Verizon's row gives `us_vzw` and its settings as before, with the prefix Android's own `iin` table holds for that pack. Hologram's row gives the wildcard pack with what the capture showed (the three profiles, the attach message after them, the mask G#3FE, `hologram` for the call). That row stands in for the pool: a pool line's access point name is to come from whoever issued the profile, and the row goes then.
- **The pack's manifest id is read on the device**, from the vendor image's own text list beside the database (`manifests_symbolic_link_mapping`, one pack a line), so it is always that image's own. A pack the list does not hold stops the setup, said by name.
- **A line no row names** gets the wildcard pack, the two profiles that name no carrier, and no data call, said once: no access point name is guessed. Not yet tried on a device.
- **Android's database is not read.** A reader for it comes only if a person's own SIM needs its exact pack (W3).

Measured on husky with the driver built from the tree: the wildcard pack by the list's id, registered as a roamer A#5.9 s after the setup began, the call up at once. Then one page fetched over the call alone (payloads/httptest, `ip`'s cellular-only mode): the name resolved in 325 ms, connected in 213 ms, 200 OK, and the bytes the same as the host's own fetch of that page (the same FNV-1a 64 once the host's copy is given the chunk framing the test counts in).
Verizon's row is unchanged in its bytes and not tried since the change: no Verizon line is on husky.
Not checked: whether komodo's and the 8a's vendor images carry the same list.

**A profile switched under ferros, with the driver running (same night).** The second Hologram profile enabled on the chip (ES10 EnableProfile thru the driver's op G#13): the chip answered 0, the call was lost, the CP named the SIM again (a new G#4602) and took its manifest, and with nothing more sent the data stack stayed unregistered for the A#80 s watched.
The driver now runs the radio's setup again from the manifest's answer whenever the CP names the SIM again (the subscription, the line's profiles, its attach message, its allowed networks, data on).
With that, the switch back to the first profile: the setup sent within A#16 ms of the manifest, registered as a roamer A#6.4 s later, the call up at once, no restart of the driver.
The second profile itself did not register (registration state byte G#14, not read against the vendor's table yet): its line may not be active on Hologram's side, which is not checked.

## The sponsor's side by its API (2026-12-02)

Hologram's REST API (docs.hologram.io/api/v1; the OpenAPI document at dashboard.hologram.io/api/1/docs/openapi.json; HTTP basic with an API key and an organization id, which live in keys/hologram and never here) covers what Wāteo's pool needs without the dashboard, and settles W4 and W5 in part:

- **The pool**: `POST /links/cellular/bulkclaim` activates profiles by ICCID or EID range, up to 2500 at once; `GET /devices` lists them with their profiles; `POST /devices/transfer` moves them between organizations; tags for the carriers and the states.
- **Cutting a device off**: `POST /devices/{id}/state` with `pause`, which "prevents the device from passing any data on all profiles", and `live` to resume; the batch forms for many. This is the revocation lever behind a device reported taken, on the sponsor's side beside Wāteo's own ticket refusal.
- **Accounting**: `GET /usage/data/`, `/daily` and `/monthly` per SIM; `GET /devices/opensessions`; `GET /devices/{id}/webhook` for session events; usage limits per SIM (`POST /devices/{id}/usagelimit`) as a second ceiling.
- **Plans and money**: `GET /plans/pricing`, `changeplan` per SIM, the organization's statements as CSV.
- **Not in the API**: no endpoint returns or regenerates an eSIM activation code, and nothing says whether a code downloads twice; profiles are ordered thru the store and their codes arrive as the order's CSV and PDFs. So the pool's supply is an order at a time, and the question of a second download is answered only by trying it (one of the two test codes, once the SGP.22 client exists).
- **No lock to set on the sponsor's side** (the whole OpenAPI document read again for it, 2026-12-14, 66 paths; a stretch of the device and link schemas came back summarised): nothing binds a SIM or a profile to an IMEI, nothing restricts destinations (no firewall, allow-list or routing rule), the APN is read-only, pause is a SIM's whole and never one profile's, and nothing pushes a change of IMEI; a session's usage record carries the IMEI that used it, after the fact. The usage limit is `data_limit_bytes`, an absolute count at which the SIM pauses; the document says neither how soon nor whether it may be set below current usage.

The gateway-side adapter for this, Wāteo's and not ferros's (build order step 6), is one small std process holding the key: claim, pause, resume, read usage; it never meets a member's identity, only the pool's ICCIDs, which is the unlinkability the Privacy page promises.

## Open

- **W0. The tunnel's protocol**: proposed above, Wāteo's own small one (ticket-based, a hybrid post-quantum handshake, lean frames), rather than Photon Transport or WireGuard as they are.
- **W1. One device or several**: whether a person's service runs on one device at a time or on every device they attest on at once; either way it is the ticket's limit on Wāteo device keys per Wāteo key, never a list on the membership.
- **W2. The gateways**: run by Wāteo as its own service, or riding FGTW's network (FGTW's peers, "Claude memories/fgtw_duna_runanga.md"); either way placed beside the supplier's breakout points.
- **W3. Bring your own SIM**: kept as today (any carrier, the person's business) beside Wāteo, or Wāteo only on ferros devices.
- **W4. The supplier and SGP.22**: answered 2026-12-27, Hologram issues SGP.22 profiles that download to a device's eUICC by an activation code ("Step 2's reference, measured").
- **W5. The profiles' shape**: one profile reaching all three networks with the device choosing the network, or one profile per carrier; and whether a profile downloaded but disabled costs anything.
- **W6. Hosting**: where the supplier's packet gateways are, whether it offers cloud interconnect or only IPsec, and cloud against colocation by egress cost.
- **W7. Pay** for the people who build and run it: how it is set and approved (the rest of money's edges settled above, 2026-12-02).
- **W9. The on-ramp**: whether wateo.net offers an embedded card-to-USDC on-ramp (the on-ramp's KYC, never Wāteo's) beside the plain address, given that joining was decided to happen only on the device.
- **W10. The Lightning tab**: a direct channel from each device to Wāteo's node (instant, feeless, Wāteo only receives, no routing of anyone's money, the member's balance theirs until a signed update) for small frequent payments, built only if the pilot shows people pay that way; on-chain quarterly bitcoin and Litecoin cover the pilot.
- **W11. Transferable notes**: a byte note handed member to member over Photon, bearer style, the community's own instant feeless unit with no chain; closed-loop prepaid credit for one merchant's service, which counsel confirms stays out of money-transmission law.
- **W8. The blind signature**: Chaum's RSA blind signature has perfect blinding, so no computer, quantum included, ever joins a payment to a spend; but a quantum computer could forge its signatures, so the ledger would need to move to a post-quantum blind scheme before one exists, and those are young. Which scheme, and the credit notes' sizes.
