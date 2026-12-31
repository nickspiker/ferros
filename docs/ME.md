# Me: what a person keeps about themself

Status: a draft for the owner to mark up, 2026-12-31. Nothing here is built.
Owner, 2026-12-31: "Do we have a 'Me' section in settings that you can set your perferred name, address, passport number, selfie, shit like that?", then, of the name and avatar that Photon edits today: "Looks like that needs migrated from Photon too. Yes, write up your proposed design for the identity management".

Every part is **Proposed** unless it quotes the owner or cites where it was decided.
It adds no store, no format and no sharing scheme of its own: it is a page and a few kinds over what is already designed (IDENTITY-SPACE.md, FACETS.md, STORE.md, AUTH.md, photon docs/identity-profile.md).

## What exists today

- **The preferred name and the avatar pin** are facts of the person's identity space, kind `self`, by field (`name`, `avatar_pin`); their codec is fgtw::profile (IDENTITY-SPACE.md "What is in it"). Photon reads and writes them. ferros's identity service and Settings do neither.
- **Photon's profile** (photon docs/identity-profile.md, "The profile", mapped 2026-07-14, its Stage C not built): a per-field card the person owns, the name and avatar always shared, everything else unchecked by default and shared per field, per contact, each field sealed under its own field key.
- **Places** (FACETS.md, proposed, not built): the person's saved places, kind `SPOT`, handed to a kist one at a time.
- **The hold** (STORE.md, step 0 built and run on the Pro): items with cards, found by kind. Pick and offer are not built.
- **Approve and require attest** (AUTH.md, built): a change or a view that waits on the handle, over what the person was doing.
- No Me page, and no kind for a legal name, a document or a portrait.

## The model in plain words

**Me is the person's own record of themself: one page in Settings, kept in their identity space, the same on every device of theirs.**

- **Nothing is required.** The handle is the identity; every field may be empty and the page says so (as Photon's profile already rules: "Photon never asks for any of it").
- **Nothing leaves by default.** A field is on the page because the person typed it there. Each way out is its own act, below.
- **It is the identity's, never the device's** (owner, 2026-12-11: a person's choice follows them). A new device of the fleet has it at its first pull.
- **A locked device shows none of it.** It lies in the identity class, which opens only with the person.

## Three tiers, by the harm if taken

The split follows the threat model (design against harm, not observation).

| Tier | What | To see it on the page | To hand it out |
|---|---|---|---|
| 0, shown | preferred name, avatar | nothing | every contact has them (Photon's always-shared slots); a kist by be you |
| 1, kept | legal names, date of birth, places, other words about the person | attested, as any Settings page | one field at a time: a pick for a kist, a checked field for a contact |
| 2, guarded | government documents and their numbers, the portrait taken for them | an approve, each time | a pick only, behind an approve; never to a contact unless the owner says so (decision 3) |

A field's tier is the field kind's, set where the kind is minted; the person may raise any field of theirs to guarded and may not lower a guarded kind.

## What a field is

A field is one fact of the person's space, kind `self`, as the two that exist are: the fleet, and which field.

- **Which field is an idea** (IDEAS.md: 32 bytes, `hi`, named by its first English phrasing), so "date of birth" is the same field to every device, every kist and Photon, and reads in the person's language. The project mints the common ones; nothing stops a person adding one of their own words.
- **Its value is typed**, never text standing in for something else: words as `x`, a date as Eagle time `e`, a place as LOCATION.md keeps one with the address words the person typed, a person as their handle proof, a picture as an item of the hold (below).
  A document's number is words: it has letters, a person reads and types it, and nothing computes on it.
- **Several of a kind.** Two passports, three addresses: each is its own fact, told apart by a random id minted when it is added, with the person's label for it as words. No count is fixed anywhere.
- **Cleared is a tombstone**, as `self` already has it, so a clearing reaches every device and every contact it was shared with.
- **No versions, no bin** (owner, 2026-11-11, of the hold: "always overwrite"; "Gone at once, no bin ever"). Changing a field replaces it.
- **Every change is kept at once** and pushed to the fleet as every fact is.

The kinds to mint first:

0. preferred name, avatar (exist as `name`, `avatar_pin`; they move to ideas with the rest, and no reader is kept for the two old field names).
1. given name, family name, full legal name.
2. date of birth.
3. place: the person's `SPOT`s as FACETS.md has them, one of them marked home. The Me page and the Places page are one list, not two.
4. emergency person: one of the person's people, by handle proof, and words beside it.
5. document: passport, driving licence, national identity card, and "other document". Each has an issuer (words), a number (words), an expiry (Eagle time) and any number of pictures of it.
6. portrait: a plain picture of the person's face for a document or a check, apart from the avatar, which is whatever they like.

## Pictures are items

A document's scan and the portrait are pictures, far larger than a fact, and the space is for small typed facts (fgtw.org keeps 1 MiB of it).
So a picture is an item in the hold, of a kind the project mints ("identity document picture", "portrait"), its card naming the field it belongs to, and the field holds the item's id.
It is encoded as a still Lumis keeps is encoded: no new format (AGENT.md rule -1).
Its body follows STORE.md's fleet rule for bodies (open there: question 8), with one difference proposed here: guarded items' bodies are never left off a device of the fleet by choice of storage, so the passport is on the device in the person's hand when they need it.

## The guard on tier 2

**To see a guarded field is an approve** (AUTH.md "Approve on the attest screen"): the page shows that a passport is kept, its label and its expiry, and the number and pictures only after the handle (or an allowed tag) is given, for that viewing.
Leaving the page ends the viewing.

**And a second seal, so the guard is a key and not only a gate.**
The space is sealed under the fleet key, which every device of the fleet holds while unlocked.
A guarded field's value, and a guarded item's body key, are sealed again under a guarded key derived one way from the identity seed.
The kernel hands that key out only as an approve settles on a typed handle, to the identity service, for that viewing, and wipes it after.
Unlock at boot keeps the seed for the device's own start and does not stand in for the approve.
So a device taken while unlocked gives up the name and the addresses a thief could read off the page anyway, and not the documents; and fgtw.org's sealed copy of the space holds them under two keys, one of which no device stores for this purpose.

The honest limit: the identity seed is derived from the handle (identity_seed_is_handle_derived), so the second seal is "something the person knows", exactly as strong as the handle, on top of "a device of the fleet".
It is not a hardware secret.

## The ways out

**0. The page.** Settings, first in its list: Me. Tier 0 at the top (the name, the avatar's circle), tier 1 as rows, tier 2 as closed rows that open by an approve. A row is edited where it lies; a picture is taken thru Lumis or picked from the hold.

**1. A pick, for a kist** (FACETS.md "Pick, don't share", decision D4 accepted). A fifth sheet beside the four: **a detail of yours**.
The kist declares in its signed capsule which field kinds its button may ask for, with a reason, as it declares every want.
Its button, under the tap's one-shot ticket, raises the system's sheet with the person's fields of those kinds; the person picks one or cancels; the kist gets that one value.
A guarded field asks for the approve before it is handed.
Once is once: the kist keeps what it was given and holds no standing right.
There is **no facet for Me**: no kist is ever granted the record, a tier of it, or a kind of it for later. FACETS.md's never list gains "your record of yourself, as a whole".

**2. A checked field, for a contact** (photon docs/identity-profile.md, "Disclosure: grants only" and "Per-field mechanics", decided 2026-07-14): the person checks a field for a contact, the field's key is sealed to that contact's identity key, an update reaches everyone it is checked for, and unchecking rotates the key.
That scheme is Photon's and fgtw's and is taken whole.
What changes on ferros is who holds the field keys and makes the grants: the identity service, which Photon asks thru its facets endpoint, as it asks for its binding today. No kist holds a field key.

**3. Shown on the glass.** A document opened full screen to hold up to someone. It is the page's own view after the approve and needs nothing more; listed so that it is not built as a share.

## What moves out of Photon

On ferros the person's own name and avatar are edited on the Me page, not in Photon (as the handle screen left Photon on ferros on 2026-11-14: FACETS.md "no handle screen on ferros").

- **The identity service** gains the own-record calls: list the fields, read one, set one, clear one, each only while the person is present, the guarded ones only inside an approve. The map's Me page is their only caller with the Settings right.
- **Photon on ferros** shows the name and avatar it is handed and opens the Me page to change them. Its per-contact checkboxes stay in Photon, where the contacts are, and act thru the identity service.
- **Photon on Android and the desktop** is the identity service there (FACETS.md "On other platforms"), so it carries the same page and the same calls inside itself. One Photon, one codec.
- **The codec** is fgtw's (`fgtw::profile`, grown from two fields to fields by idea), shared by the identity service, the map and Photon, and is the Photon session's crate to change.

## Rules

- The handle is never a field, never on the page and never at rest (identity-profile.md "The shift").
- The system never fills a field in for the person and never infers one.
- A notification, a log line and the console never carry a field's value; a guarded field's value is never logged even as a length.
- Removal of the identity from a device (unbind, AUTH.md) takes the record with the rest of the identity class; destroying it is destroying keys, never overwriting sealed data (owner: no needless writes).
- Nothing of Me is read by the kernel; it carries the guarded key and the approve, and understands neither field nor value.

## To build, smallest first

0. **fgtw** (the Photon session's): `self` fields by idea with typed values and an id for repeated ones, the tier on the kind, known answers; the guarded seal's derivation.
1. **The identity service and the map**: the own-record calls, and the Me page with the preferred name. The avatar follows once a picture can be picked.
2. **Tier 1**: names, date of birth, the emergency person; places once `SPOT` is built (FACETS.md build step 3).
3. **Tier 2 without pictures**: the document fields, the approve to view, the kernel's guarded key.
4. **Pictures**: the two item kinds, taken thru Lumis, on the hold's pick and offer (STORE.md build step 1).
5. **The "detail of yours" sheet** and the capsule's declaration of field kinds.
6. **Photon**: its Stage C per-field grants made by the identity service, and its own editor retired on ferros.

Steps 0 to 2 need nothing unbuilt beneath them. Steps 4 and 5 wait on the hold's picks.

## Decisions for the owner

0. **The name.** "Me", from the owner's own word, for the page and this document. Or another.
1. **The tiers** as drawn, and which kinds are guarded. Proposed guarded: every document, its number and pictures, and the portrait. Date of birth and addresses are tier 1.
2. **The second seal on tier 2**: a guarded key from the identity seed, released only by a typed approve, never by unlock at boot or a tag. A tag is something the person has, and the point of this seal is something they know.
3. **Guarded fields and contacts.** Proposed: a guarded field cannot be checked for a contact at all; a person who must send a passport hands its picture to a kist by a pick and sends that. Or allow it behind an approve.
4. **The guard is on from the start.** AUTH.md has every guard off out of the box; tier 2's approve is not a guard a person turns on, it is how the tier works. Or make it a guard like the others, on by default.
5. **fgtw.org's copy.** The sealed space it keeps would hold tier 1 fields under the fleet key and tier 2 under both keys. Proposed: yes, since it is what brings the record back to a person whose only device is lost. Or keep tier 2 on the fleet's devices alone.
6. **Something for a stranger who finds the person.** An emergency card (a name, an emergency person, words such as an allergy) shown on the attest screen of a locked device, each line chosen by the person, off unless they turn it on. It is the one way anything of Me would show while locked, so it is asked and not assumed.
7. **A person's own field kinds.** Proposed: allowed, as words with a value of words, tier 1 unless raised.
8. **The picture's encoding**: as Lumis keeps a still. Named here because AGENT.md rule -1 makes every stored format the owner's to say.
