# Mini apps

A mini app is the web page of a developer platform application, opened
inside Tokuly from a card in a conversation. It runs in a sandboxed frame and
reaches Tokuly only through a message bridge.

| Part | Where |
|---|---|
| Manifest, review, grants | crate `tokuly-dev` (`mini_apps.rs`), migration `2401_dev_mini_apps.sql`, `MiniAppService` and `MiniAppReviewService` in `tokuly.dev.v1` |
| Bridge messages | `@tokuly/miniapp/protocol` (hosts and SDK) |
| SDK | `@tokuly/miniapp` |
| Host logic shared by the apps | `@tokuly/core/miniapps` |
| Web host | `apps/web/src/features/miniapps` (`/miniapps/<id>`, `/admin/mini-apps`), the manifest form on `/developers/apps/<id>` |
| Mobile host | `apps/mobile/src/features/miniapps` (`/miniapps/<id>`), `patches/react-native-webview@14.0.1.patch` |
| Sample (割り勘), development only | `apps/miniapp-sample` |

## Review

```
SetMiniAppManifest ─▶ draft ─SubmitMiniApp─▶ in review ─ReviewMiniApp─▶ approved (draft copied to live)
       ▲                                         │                   └▶ rejected (note to the owner)
       └──────────── any edit: a new revision, back to draft ◀───────┘
```

- A manifest is a name (1-30 characters), an icon, a launch URL and the
  mini-app scopes it asks for. People open the approved copy (`live`); an
  edit makes a new draft revision and the approved copy keeps running until
  that revision is approved.
- A moderator decides on the revision they read (`REVIEW_OUTDATED` when it
  changed or was decided since; one decision wins when two are made at once)
  and never on their own application (`OWN_APP`). Rejecting needs a note.
  The owner is notified (`dev.mini_app_reviewed`).
- Review pins the name, icon, launch URL and scopes, not what the server at
  that URL serves: it can change its pages at any time, and draw anything in
  the frame, a fake sign-in form included. People report a mini app from its
  page's menu (`SUBJECT_TYPE_APP`); moderation takes the application down.
- A mini app goes with its application: unusable while the application is
  disabled by moderation or its owner suspended, deleted with it. The owner
  can take it out of Tokuly (`DeleteMiniApp`) unless moderation disabled the
  application.

## Opening one

A card is a chat message whose text ends in `<web origin>/miniapps/<app id>[?p=<path>]`;
clients draw it as the mini app's card. Opening it loads
`/miniapps/<id>?p=<path>&c=<conversation>&o=<approved origin>` as a new page:

- The page's Content-Security-Policy makes `o` (a bare `https` origin; `http`
  on a loopback address outside production) its only `frame-src`: no link
  preview player either, since the bridge answers that frame's window. The page frames the mini app only after `GetMiniApp` confirmed that
  origin, and reloads itself with the right one when they differ, so a
  hand-made `o` allows a frame nothing ever loads.
- The frame shows the launch URL, or the card's path on the same origin.

## The store

`ListMiniApps` lists the approved mini apps people can open, most recently
approved first, and narrows them to names containing a search. An
application that is taken down, or whose owner cannot use Tokuly, is left out
as it is everywhere else. In a chat, 「＋」→「ミニアプリ」 opens it as a picker on
the web and on the phone. The mini app picked is sent as its link alone
(`miniAppMessage`), which every client draws as its card.

## Security model

- **Sandbox.** `sandbox="allow-scripts allow-forms"`: an opaque origin
  (no cookies or storage of any site, no access to the page around it), no
  top navigation, pop-ups or dialogs. `allow=""`: no powerful features.
  `allow-same-origin` stays off; everything a mini app fetches, its own
  module scripts included, is a CORS request from origin `null`, so its
  server answers with `Access-Control-Allow-Origin: *` and no credentials.
- **Pinned origin.** `frame-src` holds the approved origin alone, so neither the
  mini app nor anything it links to can turn the frame into another site.
  Launch URLs are `https`, on a domain that is not Tokuly's or under it.
- **Who is talking.** The host answers a message only when it comes from the
  frame's window with the opaque origin `"null"`; anything else (the page
  itself, another frame, an extension) is ignored. Answers go to that window
  with target `*`, the only way to address an opaque origin, which the
  pinned origin makes safe. The SDK sends only to the parent, addressed by
  the origins the mini app lists in `hostOrigins` (the browser delivers to
  the parent only under its real origin), and from the first answer on reads
  only that window's messages from that origin. It does not use
  `document.referrer`, which a page the frame navigated to does not have.
- **People.** A mini app never learns Tokuly's user IDs or handles. Each
  person has an ID of their own per mini app, a keyed hash of the two IDs
  under the server secret (`GetMiniAppPeople`): stable for that mini app,
  unrelated across mini apps, new when the secret is replaced. Besides it a
  mini app gets a display name and a picture. Friends who are minors cannot
  be picked (shown disabled, `CheckMiniAppFriends`; refused as
  `PERSON_NOT_SHAREABLE`); a minor's own `profile` gives their ID and name,
  no picture.
- **Scopes.** Mini-app scopes, not API scopes, and no token: `profile` (the
  person) and `friends` (friends they pick each time). A call needs a scope
  the approved manifest asks for (`SCOPE_NOT_REQUESTED` otherwise) and that
  the person granted. The first such call asks once for every scope of the
  manifest; the grant is stored (`GrantMiniApp`) with the approved origin
  and scope set it was given for, so a newly approved copy that changes
  either asks again. It is withdrawn from the page's menu. The buttons that
  hand something over (allow, give, send) work only after their sheet has
  been in front for a moment, because the mini app chooses when a sheet
  appears; after a "no" it cannot open another for three seconds. Once
  one is pressed, the sheet stays until what it handed over is done, and
  only the call it answers hears the result.
- **Sharing.** A card is posted only after the person sends it from a sheet
  that shows it and names the conversation it goes to, as an ordinary
  message from their session into the conversation the mini app was opened
  from: chat's own rules apply. Its message ID is made once per request, so
  sending again after a lost answer posts it once.
- One sheet at a time (`BUSY`). Location and coin payments are not part of
  the bridge.

## Bridge messages

Request `{ protocol: "tokuly.miniapp.v1", id, call }`, answered once with
`{ protocol, id, ok: true, result }` or `{ protocol, id, ok: false, error: { code, message } }`.

| `call.method` | Fields | Needs | Result |
|---|---|---|---|
| `hello` | — | — | `{ path, language, inConversation, grantedScopes }` |
| `getProfile` | — | `profile` | `{ id, name, avatarUrl }`: the mini app's ID for the person |
| `pickFriends` | `max` (1-20, default 20) | `friends` | the picked people, as `getProfile` |
| `shareCard` | `card: { title (1-60), text (≤200), path (on the mini app's origin, ≤500) }` | a conversation | `{ shared: true }` |
| `requestSignIn` | `codeChallenge` (RFC 7636 `S256`) | `account` | `{ code }`: a one-time code for the mini app's server |
| `close` | — | — | `{ closed: true }`, then the page goes back to the chat |

Error codes: `INVALID_REQUEST`, `UNKNOWN_METHOD`, `SCOPE_NOT_REQUESTED`,
`CONSENT_DENIED`, `CANCELLED`, `NOT_IN_CONVERSATION`, `BUSY`, `UNAVAILABLE`.

## Signing in to the mini app's server

With the `account` scope, a mini app's server can know who it is talking to
without trusting its page. The design and threat model are in #916.

- The server makes a PKCE verifier for the browser session and gives the page its
  `S256` challenge. The page calls `requestSignIn`, and Tokuly
  (`StartMiniAppSignIn`) puts an authorization code in the OAuth store for the
  mini app's application, scope `miniapp:account`, backed by the session that
  asked. It is redeemed once, within the code lifetime. The page hands the code to its server, which
  redeems it at `POST /oauth/token` (`authorization_code`, `code_verifier`, the
  client secret) and introspects the token at `POST /oauth/introspect` (RFC 7662,
  authenticated as the client).
- Introspection describes only a client's own `miniapp:account` tokens. Its
  `sub` is the person's ID for this mini app: the bridge's `id`, an HMAC per app.
  The Tokuly user ID the store keeps inside never goes out. Every other token
  is `active: false`.
- A `miniapp:account` token opens no API: the token verifier refuses it. Neither
  consent screen grants that scope (`SCOPE_NOT_ALLOWED`), and only an
  application with a client secret may ask for `account`
  (`MINI_APP_SCOPE_NEEDS_SECRET`).

## In the mobile app

The card opens a native screen: Tokuly's bar, the mini app in a web view,
and the same bridge, rules (`@tokuly/core/miniapps`) and sheets as native
sheets. The SDK sends through `window.ReactNativeWebView.postMessage` and
reads messages that no window sent; the app answers by dispatching one in
the main frame, only while it shows the approved origin.

- **Pinned origin.** The page goes nowhere but the approved origin
  (`mayLoad`; not by `originWhitelist`, which hands what it refuses to other
  apps); a page that still ends up elsewhere is taken down as soon as its
  address shows it (a form post Android does not ask about). Android
  decides in the web view itself (`pinnedOrigin`, the patch): the approved
  origin loads at once, any other host is refused, without waiting for JS.
  Only URLs without a host go to JS there, and an answer later than 250 ms
  refuses them (`refuseUnansweredLoads`; the library would allow the load).
  Frames inside it may load embedded HTTP(S) pages, plus `about:blank`,
  `data:`, and `blob:` documents while their parent remains on the approved
  origin; iOS uses WebKit's target frame to distinguish an embed from a
  top-level navigation.
  Off-origin requests without a target frame (`_blank`/`window.open`) and
  custom URL schemes are refused; same-origin new-window requests stay in
  the current view.
- **Who is talking.** Any frame can reach `ReactNativeWebView`. A message
  counts only from the main frame (`isTopFrame`, which the patch adds to
  react-native-webview's messages on Android and iOS) of the approved origin
  (the sender's origin on Android, `WKFrameInfo.securityOrigin` on iOS); where the web
  view cannot tell, nothing counts.
- **Nothing of the app.** No tokens; incognito, no third-party cookies, no
  files, no location, no new windows; location is refused natively on Android
  and iOS 27+, and a geolocation API shim is injected into every frame on iOS
  versions before that; camera and microphone are refused
  (`mediaCapturePermissionGrantType="deny"`, which
  the patch makes work on Android too). Nothing is downloaded: an empty
  `onFileDownload` (iOS cancels the download; on Android the patch keeps the
  URL from the system's download manager, which would save it to public
  Downloads and fetch it with the site's cookies). The web views' data is
  emptied before it opens and after the last web view closes, as for web
  screens.

## Development

```sh
TOKULY_DEV_MINI_APP_ALLOW_LOOPBACK=true   # the API: let a launch URL be http on 127.0.0.1
TOKULY_MINIAPP_HOSTS=http://localhost:53000 pnpm --filter @tokuly/miniapp-sample start
```

Register `http://127.0.0.1:5180/` as the launch URL, submit it, approve it
as a moderator, and send `<web origin>/miniapps/<app id>` into a chat. The
browser tests (`apps/web/e2e/miniapps.spec.ts`) start the same server.
