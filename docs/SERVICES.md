# Services in the phonebook

Status: design for the owner, 2026-12-29. Nothing here is built. It follows his question of that day ("This whole AWS and hologram and wateo and key distribution, should we stick that in the phonebook?") and his ask ("Write it up ... we do need a way to follow addresses if a server goes down"). The questions that are his are in section 8.

What it covers: how a device finds a server that something on it depends on (the satellite puck's picture source, the Wāteo gateway, the bootstraps themselves) without an address written into code, and how it follows that server when it moves or goes down.

The shape in one paragraph: a service is a key, never an address. Code names a service by a public key and a label. Where that service answers today is a small record signed by that key, kept in the phonebook beside the devices' own address sets, fetched from peers first and from a bootstrap only when nobody answers. The record holds several addresses; a device tries them in order, keeps the one that answered, and reads the record again when all of them fail. Moving a server is one new signed record and no new capsule or release.

## Decided (owner, 2026-12-29)

His answers to section 8, in its order: "0 3 / 1 fixed for now, yes. We can publish new address records with the release key / 2 Sure / 3 Let's build it, a few things will rely on it / 4 satellite images and sure / 5 it's own".

- **Three eggs** on a service record.
- **Fixed addresses for now.** A move is a new record signed with the release key on his machine. No key on a server. One exception since 2027-01-01: the satellite's content-only key in a worker (section 9).
- **Names are allowed** in a set where a host has no number of its own.
- **Build it.** The satellite puck is its first user and does not keep a compiled address once the resolver exists.
- **The labels:** "satellite images" (not "satellite pictures"), "the gateway", "bootstrap".
- **A kist asks for its own developer's services only.**
- **Carrier logos rely on it** (the same answer): "as long as we have AT&T service we point to where AT&T hosts their own logo and we show that. We don't host it ourselves. I'd like to do that for our three US carriers for now." Section 5a.

## 0. What exists (read in the tree, 2026-12-29)

- **The phonebook** (fgtw crate, src/phonebook.rs) is fixed records of 256 bytes addressed by BLAKE3 of what they are about. A device's addresses are a `DeviceAddressSet` record at `key_address_set(device_pubkey)`, which points by content hash at a set: a complete VSF document with one `addr` section per address (`ip` as `ni` or `nj`, `port` as `np`, `kind`, `seen`), at most 2^5 of them.
- **The guard is one rule**: a write must carry a time strictly greater than what the slot holds, or it is refused. That is the replay protection.
- **The signatures** are a blob of eggs the record points at by content hash, checked against the signer's bundle.
- **A device's set is signed by the device key and names a handle proof**: "I consent to be a device of this identity, and I am at every address in this set." A server is nobody's device, so that record as it is does not fit a service.
- **ferros publishes its own set** (payloads/fgtw `announce_step`, run on husky and komodo 2026-12-16) and asks fgtw.org for others. The device-to-device frame for phonebook records (the owner's step 2 of 2026-12-16) is not built.
- **The satellite puck's source** is the build's: `FERROS_SAT_SOURCE`, a host name and port compiled in, the name resolved by the ip process's resolver (std/sat net.rs). The capsule published 2026-12-29 carries a temporary AWS machine's name.
- **Kists already work the other way**: a capsule is named by its BLAKE3, and its developer-signed entry names the hosts it can be had from (KIST-DISTRIBUTION.md).

## 1. The record

One new record kind in the phonebook, a **service address set**.

- **Where it lives:** at a key derived from the service's public key and its label, under a domain of its own. One key may run several services (the owner's developer key: the satellite images today, another kist's fetch tomorrow), so the label is part of the address.
- **Of what**, where one label covers many of a kind: an unsigned number beside the label, part of the key's derivation and a typed field of the record, never digits inside the label. "carrier icon" of network code 310410 is one record, of 311480 another.
- **The label** is a short English phrase, hashed (English internal labels, as every hashed phrasing). "satellite images", "the gateway", "bootstrap", "carrier icon".
- **What it says:** "the service of this key under this label answers at every address in this set", with its time. No handle proof: a service belongs to a key, not to an identity.
- **The set** is the devices' set document with two more fields an entry may carry:
  - `way`, an unsigned: what is spoken at that address (plain HTTP over TCP, Photon Transport, the phonebook's own frames). A reader skips a way it does not speak.
  - `name`, where the address is a host name and not a number. Some hosts have no address of their own to write down: kists.fgtw.org is a bucket behind a shared front, reached only by its name. An entry is a number or a name, never both. A numbered entry needs no resolver, so a service that can be numbered should be.
  - `path`, where the service is one thing at a fixed place on a host and not a server of ours (a carrier's own icon, section 5a): the place on that host, as the host spells it.
- **Order in the set is the signer's preference**: first is tried first.
- **Signed by the service key alone**, with the eggs its kind calls for (question 0).

## 2. Following a service

This is the part the owner asked for by name.

- **Several addresses, tried in order.** A fetch goes to the first entry. If it does not connect or does not answer, the next. The device keeps in its vault which entry answered last and starts there next time.
- **All of them failed: read the record again.** From peers first, then a bootstrap. A record with a later time replaces the kept one and the fetch goes again. A record no later than the kept one changes nothing.
- **No timer and no polling.** A record is read again on three events only: every address failed; a peer handed over a later record when the two met (the same exchange that carries phonebook records and kist entries); the consumer starts after the device's network changed. A working service is never asked "are you still there".
- **Nothing answers and no later record exists: a clear refusal.** The person is told the service does not answer, by its label. No guessed address, no older address tried again in a loop.
- **A device never goes back in time.** It keeps the latest time it has taken for each service and refuses anything earlier, from any source, so an old record replayed by a peer or a bootstrap cannot move it back to a dead or captured address.
- **Moving a server** is: bring the new one up, sign a set that lists the new address first and the old one second, publish it. Devices that reach the old one keep working until it stops; devices that cannot reach it find the new record. When the old one is gone, sign a set without it.
- **Who can sign when a server's address changes by itself** is question 1. The owner's rule is that no signing key is ever on AWS, so a server there cannot announce its own new address.

## 3. Where the first copy comes from

- **Shipped with what needs it.** A capsule carries its services' records as signed at the build; the release carries the system's. This replaces the bare compiled address: the baked thing is the signed record itself, so it is checked like any other copy and anything later replaces it.
- **Kept in the vault** once read, per service, with the entry that answered last.
- **Peers, then a bootstrap,** for anything later.
- **The bootstraps are a service too.** The list of places a device may ask when no peer answers is a set under the ferros key with the label "bootstrap", shipped in the release. fgtw.org is one entry of it. Another avenue is another entry, signed and published the same way, reaching devices by the same exchange. Which avenues there are is for the hui; this design only gives them a place.

## 4. Who signs which

| service | key | first copy |
|---|---|---|
| the satellite puck's images | the owner's developer key, the kist's own | in the capsule |
| the bootstraps | the ferros key | in the release |
| the Wāteo gateway | the ferros key | in the release, and it must be: on a cellular line the phonebook is reached thru the gateway, so the gateway cannot be looked up first |
| the kists directory and its capsule hosts | the ferros key | in the release; capsules themselves stay as they are, named by hash with hosts in their entries |
| the weather puck's forecast | the ferros key | in the release |

Not in the phonebook:
- **Anything of the Hologram account**, and Hologram's own endpoints: those are theirs, reached by their names, and the provisioning server's address arrives inside the activation code.
- **Any secret key.** The phonebook carries public keys and signed statements only.
- **A person's own choices** (a WiFi network, a home server of theirs): those are settings of the identity, not services of a key.

## 5. What a kist sees

- A kist asks the system for "my developer's service under this label" and gets a connection, not an address. The fgtw process resolves, tries, follows and keeps; the kist's code holds a label and nothing else.
- A later step, proposed and not part of the first build: a narrower right beside `udp`, "its developer's services", under which the system connects a kist only to addresses its own developer signed. The card would then say whom a kist talks to.

## 5a. A carrier's own icon

The owner's rule of 2026-12-27 stands (RADIO-CONTROLS.md "Naming the carrier"): the carrier's name as text always; its logo never in ferros, a release or any server of his, fetched by the device from the carrier's own site and kept. The table that rule said ferros ships (network code, name, the icon's address) becomes records here, so an address a carrier moves is one new signed record and no release.

- **One record a carrier**, under the ferros key, label "carrier icon", of that carrier's network code. Its set has one entry: the carrier's own host by name, the way HTTPS, the path of its icon.
- **Which network codes are one carrier** (each of the three has many) is a table the release carries: network code to name and to the one code its record is under. It holds names and numbers, no addresses and no pictures.
- **When it is fetched:** when the device has that carrier's service and holds no icon for it. Kept in the vault after; never fetched again while kept.
- **Who fetches:** the `fetch` process, the one that speaks TLS on the device, which is not built (whether rustls builds for ferros's std target is untried). Until it is, the name stands alone, as the rule says.
- **The first three:** AT&T, T-Mobile and Verizon. Each answered at `/favicon.ico` over HTTPS only when measured on 2026-12-27.
- **What is shown** is what the carrier serves, decoded on the device and never stored anywhere but that device's vault.

## 6. What can go wrong

- **A stale record replayed:** refused by the time rule at every store and on every device (section 2).
- **A record held back** by one source: a device asks more than one source now and then, as for kist entries.
- **The service key stolen:** whoever holds it can send a service's users to another address. What comes back is still checked wherever it is checked today (a capsule by its hash and eggs; map and satellite cells by signed lists of hashes once those are built), so a redirect is a refusal to serve, or a watcher, not a forgery. A service whose answers are not checked by anything gains nothing from this design on that point and should say so on its card.
- **The record's host down:** the kept copy and the peers still have it. Only a device that is new, alone, and holds an outdated shipped copy needs a bootstrap.

## 7. Order to build

0. The record kind, its key derivation, its signing bytes and its verification in the fgtw crate, with the two set fields. The crate is the Photon session's, so this step is agreed with them first.
1. A tool verb that signs a set with a key by path and publishes it (beside `kistcat entry` and `publish`), run on the owner's machine.
2. The store for it on fgtw.org's side, by the phonebook's own rules.
3. ferros's fgtw process: resolve by key and label, the kept copy, the order of tries, the three events of section 2, the refusal.
4. The satellite puck takes its source from it, its capsule carrying the first copy (the pucks session's change).
5. The release carries the system's sets: bootstrap, gateway, directory.
6. Device-to-device exchange of these records, with the phonebook's own frame when that is built.
7. The `fetch` process, then the carrier icons on it (section 5a).

## 8. Questions for the owner (answered 2026-12-29, see "Decided")

0. **How many eggs on a service record?** By the 2026-12-20 rule, three for code, keys and identity, two for content. An address is neither a key nor content. Three is the safe reading; two is smaller. Recommended: three, since a forged record redirects every user of the service.
1. **A server whose address changes with nobody at the keyboard.** Either (a) every server gets a fixed address and a move is always signed by hand on the owner's machine, or (b) the service key signs a standing delegation to a key that lives on the server and can say one thing only, "this service is also at my current address", which puts a key on AWS, tho one that signs nothing else. Recommended: (a) now; (b) only if hand-signing proves too slow in practice.
2. **Names in a set.** Allowed for hosts that have no number of their own (section 1), or numbers only, which rules out anything served from a shared front such as the kists bucket? Recommended: allowed, numbers preferred.
3. **Does the satellite puck wait for this,** or does its next build keep a compiled address until steps 0 to 3 exist? Recommended: keep the compiled address until then; it is the same address the first shipped record would hold.
4. **The label's wording** is hashed, so it is forever once published. The three proposed: "satellite pictures", "the gateway", "bootstrap".
5. **Whether a kist may ask for another developer's service** (a public record, so nothing secret), or only its own developer's. Recommended: its own only, until someone needs otherwise.

## 9. The satellite's signed lists (owner, 2027-01-01)

Decided in the pucks session that day. The owner, of a content-only key held as a Cloudflare worker's secret: "Cloudflare secret is fine by me." Nothing of this section is built.

What it settles: the baker on AWS holds no key (the owner's rule) and makes a new list every scan, so nothing could sign the lists of cell hashes that his decision of 2026-12-20 calls for (two eggs on signed lists, never per cell). A worker signs them.

- **The worker** fetches each new list from the baker, checks it, signs it and serves it. It is the address the "satellite images" record names, so the baker's own address stays behind it and a move of the baker needs no new record.
- **What it checks before signing:** the list is a complete VSF document of the form the puck reads, and it only moves forward from the last list signed (times advance; a closed span takes the place of its own scans and nothing else goes). A list that fails is not signed and the last signed one stays served.
- **The key is content-only.** It is made on the owner's machine, its copy kept in the keys directory, and handed to the worker as a secret. It is never in a repo and never on the baker. Its signer record (VOTE.md section 2, item 0), signed by the Satellite's developer key on his machine, says it may sign lists under "satellite images" and nothing else. It signs no code, no address record and no key.
- **Two eggs,** Ed25519 and the Spirix lattice one, as content takes.
- **What a device checks:** the list's two eggs against the content signer record, the record against the Satellite's developer bundle, and each block against its hash in the list, as now. A list may then come from any source, a peer included.
- **What the signature says and does not:** that the list is the one the worker took from the baker and that it is not older than one already seen. It does not say the picture is true: a baker that lies gets its lie signed.
- **The key stolen** (Cloudflare can read a worker's secret): false cloud pictures until a new signer record retires it, signed on the owner's machine. Nothing else.
- **The worker down:** devices show the last signed scan and no newer one.
- **This is the one exception** to "No key on a server" above, and it is for a key of this kind only.

Measured 2027-01-01 on the development box: one Spirix lattice signature (FN-DSA-512, the release tool's own signer) takes 4.3 ms native and 11.4 ms as WebAssembly under V8 (worst 15.6 ms of 16), in a 295 kB module. That is over the 10 ms of CPU a request gets on Cloudflare's free plan and far inside the paid plan's allowance, so the worker needs the paid plan.

The address is zenith.fgtw.org (owner, 2027-01-01: "zenith it is!", and of the worker, "you can wire up all the cloudflareness"), and the puck itself is named Zenith from 0.1.38.

Built that day, tools/zenith-worker, and deployed at that name: the first half, with no key and no signing. It serves `/spans/<name>.vsf` and `/blocks/<hash>.vsf` and nothing else, from Cloudflare's cache, fetching from the baker what the cache does not hold (a block kept for good, a list for 32 s). The baker's address is the worker's secret.

- **Why a cache and not a bucket:** the baker makes about 385,000 blocks a day (10 GB, measured on it that day), and a bucket charges for each write, near 50 dollars a month for those alone. The cache charges nothing, needs no credential on the baker and leaves the baker's job as it is. The blocks stay on the baker's disk for their four days as now.
- **Run that day:** a list and a block fetched thru the name came back byte for byte the baker's own, a block from the cache at the second ask, a list fetched anew after its 32 s, a block that does not exist answered 404. Before that the baker's AWS firewall let its port in from the owner's line alone, so no device off his WiFi had ever reached it; the owner opened the port to any address for the worker's sake.
- **The baker's port is open to anyone** since then. Nothing can be put into the baker thru it (it answers reads of its two folders and nothing else), so the exposure is its data out being fetched around the cache at AWS's price. Narrowing the rule to Cloudflare's ranges closes that and is not done.
- **No device has fetched thru it yet:** Zenith built with this source is the ferros session's next stow.

Not yet chosen: the signed list's own fields and the content signer record's form.
