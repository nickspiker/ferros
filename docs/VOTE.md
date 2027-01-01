# VOTE: releases a molecule approves

Status: a blueprint, from the owner's conversation of 2027-01-01. Nothing here is built. The questions in section 7 are open and his.

The owner's aim: "so I can start putting out Photon releases with not just my name on it. Same with ferros", and "the blueprint is defined, the wiring is in place so when we start taking on thousands of customers and have ten devs on this we just drop the engine in and start it".

His picture of one round: a developer fixes some bugs and adds a feature, publishes a summary, a flowchart, how it looks and the test results to the molecule (a Photon group), its members are told there is a vote, they vote (yes or no, a letter, a write-in, a full ranking), and the vote is "proven and blind".

## 0. The split: wiring now, engine later

- **Wiring** is every format and every check that a device, a tool or Photon must already hold for a voted release to be an ordinary release with different contents. It is built now and runs with one signer and one voter.
- **The engine** is the cryptography that makes a ballot blind and a signature the molecule's own. It is dropped in behind the wiring later, with no new format on a device and no release that an older device cannot read.

The test of the wiring: the day the engine goes in, the seed is untouched, the kernel's release check is untouched, and only the contents of signed documents change.

## 1. One round

0. **The proposal.** One signed VSF document posted to the molecule: the summary, its attachments (a flowchart, pictures, test results), the hash of the exact build, the options, the counting rule, the closing condition, and the hash of the member list as it stood then. The vote is on those bytes.
1. **The ballots.** Each member answers once. A ballot's content is readable by every member; who cast it is not (section 3).
2. **The count.** Every member's device counts the ballots itself under the rule the proposal named. There is no counter to trust.
3. **The signature.** A device that counted a pass gives up its part of the molecule's signature (section 4). With enough parts the release is signed. Short of that, no signature exists.
4. **The release** carries the proposal's hash, the result, and the signature. A device that takes it can show what was voted on and how the count came out.

## 2. The wiring

What must exist from the start, each usable today with one signer:

0. **A signer is a record, never a bare key.** Every check of a signature over code, keys or addresses (an OS release, a kist's entry, a service record of SERVICES.md) is made against a signer record: the key bundles that may sign, and how many of them it takes. Today the record holds one bundle and the number is one. The engine changes a record's contents, never a checker.
1. **Each release names the signer record of the next.** A device follows that chain from the release it runs. Today every release names the same record. This is the place the one-time keys of section 4 are committed, empty until then.
2. **The proposal document,** as in section 1. With one voter it is a release's notes, signed and bound to the build.
3. **The ballot document:** the proposal's hash, an ordered list of the options with a place for a score beside each and a place for a write-in, and a proof that its caster is a member who has not voted on this proposal. Today the proof is a plain signature. One form of ballot serves every way of counting, because a ranking with scores can be read as yes or no, a single choice, an approval set or a full ranking.
4. **The result document:** the proposal's hash, the hash of the list of ballots counted, the rule, and the count. It rides with the release.
5. **The molecule's message kinds** for a proposal, a ballot and a result, typed rows like every other (Photon's, so agreed with the Photon session before anything is built).
6. **What the device shows:** on an update, who signed it, and whether it was voted, by how many, with the proposal to read.

The seed stays as it is: it checks one Ed25519 signature (owner, 2026-12-17: the seed gets no new check). Section 4 is chosen so that stays true.

## 3. The engine: ballots

Blind here means unlinkable, not hidden. The content of every ballot is public to the molecule, and no one can tell which member cast it.

- **The proof on a ballot** is a ring signature over the member list: it shows that one of the members signed, and carries a tag that is the same for any two ballots from the same member on the same proposal, so a second ballot is seen and refused. It does not say which member.
- **Every way of counting for free.** Since ballots are readable, any rule is a plain function every device runs over the same list. No rule needs cryptography of its own.
- **Commit, then reveal.** During the vote a member posts only a commitment to their ballot. Ballots are opened after the close, so early ones cannot steer late ones. A commitment never opened counts as no answer.
- **Ballots travel thru other members,** so the time and the address a ballot arrives from do not give its caster away.

Known weaknesses:
- A ring signature on the members' Ed25519 keys keeps a ballot's integrity but not its blindness against a future quantum computer, which could name the caster of an old ballot. Lattice ring signatures are in the literature; none has been checked against the owner's fork.
- A member can show their own ballot to prove how they voted, so a vote can be bought. Accepted for a molecule of people who know each other; to be looked at again before a vote is open to strangers.

## 4. The engine: the molecule's signature

The key that signs is never held by anyone. It comes into being when enough members' devices have each counted a pass.

- **Each member's device holds one part,** sealed as the device holds its own keys, and gives it up only after counting the ballots itself. The owner's comparison: a key a TPM releases by policy, where the policy is "the vote passed".
- **The Ed25519 egg is a threshold signature.** The parts never come together: each device makes a partial signature and the partials combine into one ordinary Ed25519 signature under the molecule's key. Every device and the seed check it exactly as they check a release today. Nothing in it says which members took part.
- **The hash egg is a chain of one-time keys** (the owner: "think braid"). Each release commits to the one-time keys that sign the next. Signing with such a key is revealing values that were blinded, and a spent key is worthless because the release it signed already names its successors. Each member holds their own one-time key and signs the release's hash directly, and a release needs enough of them. Nothing is ever assembled in one place, so nobody can sign two different releases with it. The cost: each signature sits in a slot of its own, so this egg shows how many signed and which slots.
- **The lattice egg has no group form chosen.** Until one is, the molecule's signature is two eggs (owner, 2027-01-01: "Sounds like two eggs to me").

## 5. Three eggs on code

A release is code and carries three eggs (owner, 2026-12-17 and 2026-12-20). The molecule's signature is two. Two ways to stand:

- **First:** the molecule's two eggs ride beside the developer's three. A device wants both. Nothing is weaker than today, and no release ships on one name. The developer can still refuse a release; the molecule cannot ship without them.
- **Later:** the molecule gets a lattice egg of its own, either each member's own lattice signature with enough of them required (slots again), or a threshold lattice signature once one is proven. Then a release needs no single person.

## 6. The same wiring elsewhere

A signer record that takes several of a list (section 2, item 0) is also what the custodians and the service records need: an address or a key that changes on the word of enough of a list and not of one key. Changes to a member list are themselves proposals. This is why the owner tied the vote to "how we distribute addy's and keys".

## 7. Questions for the owner

0. A release with no passed vote: refused by the device, or taken and marked "not voted"?
1. An urgent fix on the developer's signature alone: allowed, and how is it marked?
2. Who is on a molecule's member list, and how many parts does a signature take?
3. What a yes means: "I ran it", "I read it" or "I trust it". It decides whether reproducible builds are part of the wiring.
4. Names: "the molecule signed this" with no member shown, or the members who took part shown?
5. Is shipping without the developer the aim from the first voted release, or is the first way of section 5 enough to start?
