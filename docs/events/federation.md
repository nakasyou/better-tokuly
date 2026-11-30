# federation — events, jobs and configuration

Crate `tokuly-federation`, migration `2600_federation.sql`, API
`tokuly.federation.v1` (`FederationService`), plain HTTP endpoints for other
servers (`/.well-known/webfinger`, `/.well-known/nodeinfo`, `/nodeinfo/*`,
`/ap/*`; the edge forwards them to the API unchanged). Depends on `identity`
and on `media` for its image proxy (pictures and avatars of accounts
elsewhere reach clients only through it); the notes it publishes come through
`PublicNotes`, which the server bridges to `tokuly_notes::listed`, and the
posts of accounts elsewhere that people here follow go out through
`RemoteTimeline`, bridged to `tokuly_notes::remote`. The security model is
[`docs/federation.md`](../federation.md).

## Endpoints

| Path | What |
|---|---|
| `GET /.well-known/webfinger?resource=acct:<handle>@<host>` | the actor of an account that federates |
| `GET /ap/users/<actor id>` | the actor (`Person`, `Service` for bots), with its public key |
| `GET /ap/users/<actor id>/outbox` | `Create(Note)` for the notes everyone may see; `?page=true[&before=<note>]` |
| `GET /ap/users/<actor id>/followers`, `/following` | counts only |
| `POST /ap/users/<actor id>/inbox`, `POST /ap/inbox` | activities from other servers |
| `GET /ap/notes/<id>` | a note everyone may see, or a Tombstone (410) once withdrawn |
| `GET /ap/actor` | the server's actor, whose key signs fetches |
| `GET /.well-known/nodeinfo` | where the NodeInfo document is |
| `GET /nodeinfo/2.1` | NodeInfo 2.1: software, protocol, accounts that federate, their published notes |

## Events emitted

In the transaction of the change (`tokuly_federation::events`).

| Topic | Payload | When |
|---|---|---|
| `federation.interaction.withdrawn` | `{ interaction_id, user_id }` | a reply or mention from elsewhere no longer counts: its post was deleted or narrowed there, or its account or server is gone |
| `federation.interaction.edited` | `{ interaction_id, user_id, body, edited_at }` | the post of a reply or mention was edited there and is still public: `body` is what its notifications quote now, `edited_at` the post's `updated` (never later than its arrival) |

## Notification kinds

Through `outbound::notify`, in the notes category, subject the note
(`SUBJECT_TYPE_NOTE`) where there is one; `data = { actor_url, address, url }`,
and for a reply or mention also `interaction_id` (what the events above
name) and `edited_at` (the post's `updated`, `null` if never edited).

| Kind | To | When |
|---|---|---|
| `note.remote_like` | the note's author | an account elsewhere liked it (gathered per note) |
| `note.remote_boost` | the note's author | an account elsewhere boosted it (gathered per note) |
| `note.remote_reply` | the note's author | an account elsewhere replied publicly (quoted, 100 characters; behind a content warning, the warning is quoted instead) |
| `note.remote_mention` | the account | a public post elsewhere mentioned it (quoted, as a reply) |

Likes and boosts open the note; a reply or mention opens its author's
profile here (`/fediverse/@name@host`), where they can be blocked and their
server hidden.

## Events consumed

Durable consumers `federation-notes`, `federation-accounts` and
`federation-moderation`. Every
handler reads the note or account as it is now, so a repeated or late event
changes nothing. Withdrawals are handled while the server's switch is off
too; publications are not.

| Topic | Reaction |
|---|---|
| `notes.note.created` | The note is published (`Create` to the followers' inboxes) if its author federates and everyone may see it. |
| `notes.note.visibility_changed` | A published note nobody outside its audience may see any more is withdrawn (`Delete`); a withdrawn one everyone may see again is published again. |
| `notes.note.edited` | A published note goes out again (`Update`). |
| `notes.note.deleted` | A published note is withdrawn for good; what accounts elsewhere did to it goes. |
| `identity.user.deleted` | The account is taken off the fediverse like one turned off (`Delete(Person)`); its blocks, hidden servers and interactions go now, its key, publications and deliveries once nothing is left to deliver. |
| `identity.user.banned` | The same farewell; the account stays off after the suspension is lifted until its owner turns it on. |
| `admin.content.removed` | `SUBJECT_TYPE_REMOTE_ACCOUNT` only: the account elsewhere is suspended here (follows both ways and its posts go; it is no longer heard, looked up or followed). |

## Metrics

`tokuly.federation.posts_dropped` (counter, attribute `cap`: `minute`, `day`): posts over an account's cap.

## Jobs and timers

| Name | What |
|---|---|
| `federation.deliver` `{ delivery_id }` | One attempt at one delivery (`federation_deliveries`: a note's Create, Update or Delete, an Accept or Reject, a Follow or its Undo, the account's Update or Delete): asks whether it may still go, signs it with the account's current key, sends it. |
| timer, 15 s | Queues deliveries whose retry is due (the safety net for lost jobs). |
| timer, 1 h | Drops settled deliveries after a week, turned-off accounts (their keys) a day after nothing is left to deliver, and remote actors that follow nobody here and nobody here follows after a week. |

## Configuration

| Setting | Default | |
|---|---|---|
| `TOKULY_FEDERATION_ENABLED` | `false` | The server takes part. Not in the console. |
| `TOKULY_FEDERATION_TIMEOUT_SECONDS` | 10 | One request to another server. |
| `TOKULY_FEDERATION_MAX_ATTEMPTS` | 8 | Attempts at one delivery. |
| `TOKULY_FEDERATION_RETRY_SECONDS` | 60 | First retry; each later one waits four times longer (at most a day). |
| `TOKULY_FEDERATION_MAX_FOLLOWERS` | 10 000 | Followers elsewhere per account. |
| `TOKULY_FEDERATION_MAX_FOLLOWING` | 1 000 | Accounts elsewhere one account follows. |
| `TOKULY_FEDERATION_INBOX_PER_HOST_PER_MINUTE` | 300 | Activities one server may post. |
| `TOKULY_FEDERATION_POSTS_PER_ACTOR_PER_MINUTE` | 30 | Posts (Create, Update) one account elsewhere may send; more are dropped. |
| `TOKULY_FEDERATION_POSTS_PER_ACTOR_PER_DAY` | 1 000 | The same per day. |
| `TOKULY_FEDERATION_ALLOW_LOOPBACK` | `false` | Development and tests only; refused in production. |

The private keys (`federation_accounts.private_key`,
`federation_instance_key.private_key`) are sealed with the server secret and
resealed by `tokuly rekey`.
