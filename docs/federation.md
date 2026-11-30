# Federation — the security model

Tokuly accounts can take part in the fediverse (ActivityPub: Misskey,
Mastodon and the rest). Crate `tokuly-federation`; events, jobs and settings
in [`events/federation.md`](events/federation.md).

## Who takes part

- The server only when its operator sets `TOKULY_FEDERATION_ENABLED=true`
  (off by default). While it is off every endpoint answers 404 and nothing
  is published; withdrawals already owed (a note's `Delete`, an account's
  `Delete(Person)`, also those decided after the switch) still go out.
  Switching off does not by itself tell other servers anything: their copies
  of what was published stay until each account is turned off or erased.
- An account only when its owner turns it on (off by default), and only
  while it is in good standing and an adult today: minors cannot turn it on,
  a bot goes by its owner, and an account that is suspended, deleted or (a
  transferred bot) owned by a minor is not served and sends nothing. Its
  actor then answers 404, exactly as an account that does not exist.
  Suspension also sends `Delete(Person)`, like turning it off; when it is
  lifted, federation stays off until the owner turns it on again.
- Turning it on or off is the person's own decision: API tokens cannot do
  it (`api_access.rs`, `Session`).
- Following accounts elsewhere takes the same: only an account that
  federates follows out, so never a minor, never one that is suspended.
  Turning federation off, suspension and erasure undo every follow (`Undo`).

## What leaves the server

- The account's public face: handle, display name, avatar, bot or person.
  Other servers know it by an actor ID of its own (`/ap/users/<actor id>`),
  never by its account ID.
- Its notes that everyone may see — public, account not locked, the same
  condition the notes domain applies to someone who is not signed in
  (`tokuly_notes::listed`) — as text (escaped HTML, links), content warning,
  language and the note they answer when that one is everyone's too.
  Posted after the opt-in they are delivered (`Create`); edits follow
  (`Update`). Older ones are only listed in the outbox.
- Withdrawals: a note deleted, or narrowed so that not everyone may see it
  (another audience, the account locked), is deleted on the followers'
  servers (`Delete`); its URL answers 410 with a Tombstone. Turning
  federation off or erasing the account sends `Delete(Person)`, which takes
  the account and its notes off those servers.
- How many followers it has elsewhere and how many accounts it follows
  there (counts, never the lists).
- Its Follow and Undo of an account elsewhere, to that account's server only.

## What never leaves it

Friends', followers', close friends', circle, direct and private notes;
stories, chat, location, moments, the プロフ帳 and every other domain;
attachments (for now); who the account's friends and followers here are;
whether an account that does not federate exists. Other servers learn
nothing a person who is not signed in could not read on the web.

## What comes in

Every activity posted to an inbox and every actor fetched must be
ActivityStreams 2.0 (`tokuly_federation::as2`): an object, its contexts
naming AS2's if it names any, `id`, `href` and `url` absolute IRIs,
references IRIs or objects, natural-language values text or maps keyed
by well-formed language tags (BCP 47 syntax, `icu_locale_core`; not looked
up in the registry, whose snapshots go stale: `tok` is from 2022),
collections of their kind. The values AS2 lets be written several ways
(`contentMap` for `content`, links for URLs, several types) read the
same. CI runs the W3C test documents against it: all taken and read, the
known-bad ones refused but one (an unregistered tag, `sp`).
Documents are not JSON-LD processed: expansion would drop the terms a
sender leaves undefined and cannot preload per-server contexts.

Posts of accounts elsewhere reach Tokuly only for the people who follow
them, and only:

- signed by their author (`attributedTo` is the signer, the object lives on
  the signer's server), public or unlisted (addressed to the public
  collection), not replies (a later step); a post is its author's object
  ID, so another account cannot take an ID first;
- while someone here has a follow of that account its server accepted;
  once nobody follows it, its posts go;
- as text: the HTML (its first 32 KiB) is parsed as a browser parses it
  (html5ever, through scraper) and read into paragraphs, line breaks and
  `http(s)` links (`tokuly_federation::html`); scripts, styles, every other element
  and every attribute but a link's `href` are dropped, entities decoded
  once, the text capped at 5000 characters with the links' addresses
  counted. Links say where they go: a label that reads like another site's
  address (or borrows one before an `@`) becomes the real one, and a link
  off the author's server, or to an internationalised name, is followed by
  its host as it is spelt (`xn--…`). Its original, linked from it, must be
  on the author's server (its object ID otherwise). Its own custom emoji
  (`Emoji` in its `tag`: a shortcode of letters, digits, `_ + -`, at most
  64 of them) are drawn where the text names them, their pictures through
  the image proxy;
- with up to four of its pictures (attachments whose media type is an
  image, any `https` host the egress guard admits), their descriptions
  cleaned like display names (1500 characters) and their sizes as given.
  Videos, audio and more pictures stay on the original: the post says it
  has some.

Pictures, and avatars of accounts elsewhere, never reach clients from the
other server: clients get a URL of this server's image proxy (the media
domain's `link_preview::image_proxy`, signed per URL), which fetches through
the egress guard, takes only what the `image` crate recognises as a picture
by its bytes, within its size and pixel caps, re-encodes it (metadata such
as EXIF goes) and caches it a day. The original addresses stay in the rows
of the post or actor and go with them.

They are the notes domain's to keep (`tokuly_notes::remote`, handed over
through a bridge in the same transaction), shown in the followers'
following timelines (not among friends' notes) marked as remote and
read-only, under the readers' muted words, never to a reader who is a minor
today, and kept `TOKULY_NOTES_REMOTE_RETENTION_DAYS` (90) after they arrived.
Anyone signed in can report one (`SUBJECT_TYPE_NOTE`, no owner); a
moderator's takedown hides it for good. The account itself can be reported
too (below). The author's `Update` replaces it (or, when it is no longer
public, removes it), its `Delete` removes it, the account's `Delete`
removes all of them.

Of an account elsewhere, a lookup (WebFinger on the address's host, through
`webfinger-rs`, then its actor) keeps what its actor says (below), its
profile text as plain text (500 characters), its avatar (`icon`) and header
(`image`), served through the proxy as above, its profile fields
(`PropertyValue`, at most 16, plain text), the custom emoji its name, text
and fields use, and whether it is automated.

## Reporting an account elsewhere

Anyone signed in can report an account elsewhere this server knows
(`SUBJECT_TYPE_REMOTE_ACCOUNT`, by an ID of its own here, owned by nobody)
through the same path as every report (engagement, then the admin domain's
cases). A moderator's removal (`admin.content.removed`) suspends it here:
follows both ways and its posts go at once, what it sends is acknowledged
and dropped before anything is fetched for it, and it can no longer be
looked up, followed or reported. Nothing is sent to its server.

## Likes, boosts, replies and mentions

What accounts elsewhere do to a note of ours (`Like`, `Announce`, a public
reply) or to an account here (a public mention, at most 5 accounts a post,
read from its first 20 mentions here) is kept by this domain (`federation_interactions`; one like and one boost
per account and note, a Like or Announce named on its actor's server) only while the note is published to other servers
(for a mention: while the account federates — never a minor's, never a
suspended one's) and neither side blocked the other. Undo and Delete take
it back, so does an `Update` that makes a reply or mention no longer
public; deleting the note, or the account elsewhere going, drops it.

- The note's like, boost (renote) and reply counts show them, added to its
  own: the notes domain keeps the numbers this domain hands over
  (`tokuly_notes::remote::set_counts`), set rather than added, so repeats and
  late Undos agree. Who liked or boosted it elsewhere is not listed.
- Its author, or the account mentioned, is told (`note.remote_like`,
  `note.remote_boost`, `note.remote_reply`, `note.remote_mention`;
  `outbound::notify`; likes and boosts of one note gather into one) — not
  when they hide the server, not when the server is silenced and they do
  not follow the account, not when a reply or mention holds one of their
  muted words. A reply or mention is not shown here, only quoted in the
  notification (100 characters; behind a content warning only the warning
  is quoted) and linked on its server. Deleted or narrowed there, its
  notifications go; edited there, they quote it as it reads now (a warning
  added covers the text), never older than what they quote.
- Each one kept counts towards the account's cap of posts (below).

## Servers

Staff (moderators) decide about a whole server, with a reason; every
decision is kept (`federation_instance_actions`) and listed with who made
it (`FederationAdminService`, staff console). A decision about a server
holds for its subdomains and for its name with a trailing dot too (the
strictest one counts), down to just below its ICANN suffix in the Public
Suffix List (`psl`): a decision about `b.co.jp` never reaches the rest of
`co.jp`, and an ICANN suffix itself (`co.jp`, `jp`) cannot be decided about
(`PUBLIC_SUFFIX`). The list's private entries are services handing out
names: a decision about `ngrok-free.app` covers every name under it, one
about `alice.github.io` never `bob.github.io`:

- **silence**: its posts and its accounts' interactions reach only people
  who follow its accounts;
- **limit**: that, and no new follows either way;
- **suspend**: what it sends is acknowledged and dropped before anything is
  fetched for it; nothing is fetched from it or sent to it (also no
  withdrawal); follows both ways, its accounts' posts and their interactions
  with our notes go at once. Lifting it brings none of that back.

Anyone can hide a server for themselves, matched the same way (its
subdomains too, never an ICANN suffix): its accounts' posts leave their
following timeline (what was there goes; they still follow the accounts)
and its interactions are not announced to them. Showing a server again
lifts the hiding of the domains it is under too.

## Blocks

- An account here blocks one elsewhere (from its profile, or when removing
  it as a follower): each stops following the other (Reject, Undo), its
  follows are refused, its posts no longer arrive.
- An account elsewhere blocks one here (`Block`): each stops following the
  other, and no follow goes either way until it lifts the block
  (`Undo(Block)`).

## Signatures

Built and checked with `actpub-httpsig` (MIT/Apache, on aws-lc); CI runs
the published test values of draft-cavage-http-signatures-12 (Appendix C)
and RFC 9421 (Appendix B.2.6, the Ed25519 case; Content-Digest of B.2).

- Every request to another server is signed (draft-cavage HTTP Signatures,
  RSA-SHA256, 2048-bit keys, covering the request line, host, date and the
  body's SHA-256 digest): deliveries with the account's key, fetches with
  the server's own key (`/ap/actor`).
- Private keys are made per account on opt-in, stored only sealed with the
  server secret (`tokuly rekey` reseals them) and can be replaced by their
  owner (`RotateFederationKey`; the followers' servers get the new key).
- An activity posted to an inbox is believed only with a signature that
  covers request line, host, date and digest (RFC 9421: method, target URI
  — made from this server's own address — and `Content-Digest`), a signed
  time within an hour of now (the covered `Date`; a cavage `created`
  parameter is not signed and does not count; RFC 9421 must carry its
  signed `created`), a digest that matches the body, a `Host` that is this
  server, and a key whose owner is the activity's actor and lives on the
  actor's server. A failing cached key is fetched again once (rotation on
  the other side).
- A signed request is taken once: its key and what it signed (inbox, date,
  digest) are remembered for the two hours its date can be accepted in, and
  a repeat is refused.

## Requests to other servers

Every URL comes from outside, so every request — WebFinger lookups, key
and actor fetches, deliveries — goes through the egress guard (`tokuly_core::egress`): `https`
only on default ports, no redirects, no proxy, and never an address outside
the public internet, checked on the URL, at connection time on what the
name resolves to, and on the peer that answered. A remote actor's inboxes
must be on its own host. Answers are read up to 256 KiB. Of a remote actor
only the username (ASCII letters, digits, `_ . -`, at most 64), a display
name (control, format, private-use and unassigned characters dropped,
marks of any script at most two in a row, a shown character made of at most
4 characters — 10 for an emoji — empty when nothing is left to see, at most
100; Unicode properties from `unicode-properties`), its inboxes, profile URL
and key are kept; actors that follow nobody here, nobody here follows and that
have no like, boost, reply or mention kept here go after a week.
`TOKULY_FEDERATION_ALLOW_LOOPBACK` (development and tests only, refused in
production) admits loopback addresses; private ranges stay refused.

## NodeInfo

`/.well-known/nodeinfo` and `/nodeinfo/2.1` (built with `actpub-nodeinfo`,
which follows the published schemas) say only what federation shows
anyway: the software and its version, ActivityPub, closed registrations,
how many accounts federate now and how many notes they published. No
activity figures, nothing of accounts that do not federate; 404 while the
server does not federate.

## Abuse limits

- Inboxes: activities of at most 256 KiB; per address 600 a minute, per
  remote server `TOKULY_FEDERATION_INBOX_PER_HOST_PER_MINUTE` (counted once
  the signature holds); fetches to one server at most 60 a minute for each
  requesting address (an IPv6 /64 counts as one), so nobody can use up
  another sender's share, and 600 a minute over all of them, so nobody with
  many addresses can make this server hammer a third one.
- Reads of documents: 300 a minute per address.
- Followers elsewhere: at most `TOKULY_FEDERATION_MAX_FOLLOWERS` per account
  (follows beyond are rejected). The owner can remove a follower or block it
  (its follows are rejected from then on); its server is told.
- Following elsewhere: at most `TOKULY_FEDERATION_MAX_FOLLOWING` per account;
  30 lookups a minute and 60 follows, unfollows and blocks an hour.
- Posts coming in: per account elsewhere at most
  `TOKULY_FEDERATION_POSTS_PER_ACTOR_PER_MINUTE` and `_PER_DAY` stored
  posts and edits (a repeat delivery or an edit of a post never taken does
  not count), apart from its server's inbox share; more are acknowledged,
  dropped and counted (`tokuly.federation.posts_dropped`). Deletions are
  never capped.
- Owners: 10 changes of the setting an hour, 3 key rotations a day; 60
  servers hidden or shown an hour, 1000 hidden at most.
- Staff: 60 decisions about servers an hour per moderator.
- Deliveries: retried with a fourfold growing delay up to
  `TOKULY_FEDERATION_MAX_ATTEMPTS`; any 4xx but 408 and 429 ends them. A
  withdrawn note's text leaves the delivery log at once (its unsent
  deliveries are cancelled); the log keeps a week.

Understood from other servers so far: `Follow` (accepted at once, but not
from a limited server), `Undo` of it; `Accept` and `Reject` of a follow sent
from here; `Create`, `Update` and `Delete` of posts, replies and mentions;
`Like` and `Announce` of our notes and their `Undo`; `Block` and its
`Undo`; `Delete` of the actor itself. Everything else is acknowledged and
ignored.
