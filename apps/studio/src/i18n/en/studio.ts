import type ja from "../ja/studio";

type Strings<T> = { readonly [K in keyof T]: T[K] extends string ? string : Strings<T[K]> };

/** The desktop studio's own screens. What it shares with the web's studio is in `live`. */
export default {
  appName: "Tokuly Studio",
  signIn: {
    title: "Go live from your desktop!",
    lead: "Run your stream next to OBS and keep an eye on the chat. Sign in with your Tokuly account to start.",
    start: "Sign in with your browser",
    starting: "Getting ready…",
    codeTitle: "Approve this code in your browser",
    codeLead:
      "Your browser opens Tokuly's approval page. If it shows the same code, press “Approve”.",
    codeLabel: "Confirmation code",
    openAgain: "Open the browser again",
    copyLink: "Copy link",
    linkCopied: "Link copied!",
    waiting: "Waiting for your approval…",
    expiresIn: "Expires in {{minutes}} min",
    cancel: "Cancel",
    denied: "The sign-in was denied. If you started it yourself, try again.",
    expired: "The code expired. Please start again.",
    failed: "Could not sign in. Check your connection and try again.",
    notRemembered:
      "This computer's keychain is not available, so you will need to sign in again next time.",
    safety: "Never share the code. Only your own browser signs you in.",
  },
  server: {
    title: "Which server?",
    lead: "Anyone can run a Tokuly server. Enter the address of yours (for example tokuly.example).",
    label: "Server address",
    submit: "Connect to this server",
    checking: "Checking the server…",
    change: "Change server",
    back: "Back",
    invalid:
      "That doesn't look like an address. Enter it like tokuly.example or https://tokuly.example.",
    insecure: "Only https servers can be used. Check that the address starts with https://.",
    unreachable:
      "Couldn't reach the server. Check that the address is a Tokuly server's and that you're online.",
    notTokuly: "This doesn't seem to be a Tokuly server. Check the address.",
    notKept: "Couldn't save the server. Restart the app and try again.",
  },
  views: {
    label: "Views",
  },
  overlays: {
    urlHidden: "(hidden — press show to see it)",
    previewLead:
      "Once saved, this shows the widget exactly as OBS will. Test alerts appear here too.",
    previewElsewhere:
      "This widget's URL points somewhere other than the server you chose, so it isn't shown here.",
  },
  account: {
    signOut: "Sign out",
    signedInAs: "Signed in as {{name}}",
  },
  streams: {
    title: "Streams",
    empty: "No streams yet. Start one with “Create stream”!",
    noChannelTitle: "Make a channel first!",
    noChannelBody: "You go live from a channel. It takes 30 seconds on the web.",
    openWeb: "Make one on the web",
    reload: "Load again",
    pick: "Pick a stream on the left",
    pickLead: "Its stream key, chat and live numbers show up here.",
  },
  create: {
    title: "Create stream",
    titleLabel: "Title",
    schedule: "Schedule for later",
    when: "Starts at",
    submit: "Create stream",
    submitScheduled: "Schedule stream",
  },
  edit: {
    audienceOnWeb: "This audience (a circle, close friends) is changed on the web.",
  },
  publish: {
    methodLead: "Go live straight from this app, or use OBS or another encoder.",
    app: "From this app",
    denied: "Camera and microphone access is off. Check your computer's privacy settings",
    unsupported: "This system can't broadcast from the app. Use OBS or another encoder",
    keepOpen:
      "Keep this window open. Switching to another stream or closing the app stops sending.",
  },
  stream: {
    goLive: "Go live",
    end: "End stream",
    endConfirm: "End the stream? Viewers are told, and it cannot be resumed.",
    cancel: "Cancel stream",
    cancelConfirm: "Cancel this stream? It leaves the schedule.",
    openPage: "Open the watch page in your browser",
  },
  stats: {
    label: "Right now",
    viewers: "Watching",
    peak: "Peak",
    likes: "Likes",
    gifts: "Gifts",
    giftCoins: "{{formatted}} coins",
    uptime: "Uptime",
  },
  chat: {
    slowMode: "Slow mode",
    unpin: "Unpin",
    unpinned: "Unpinned",
  },
  confirm: {
    yes: "Yes",
    no: "Not now",
  },
} satisfies Strings<typeof ja>;
