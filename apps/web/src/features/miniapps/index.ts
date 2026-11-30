/**
 * What the mini-app feature shares with other features (`docs/miniapps.md`).
 *
 * `<MiniAppLinkCard>` is how a link to a mini app shows in a chat message:
 * its icon and name and a button that opens it with the conversation it was
 * sent in, as far as the viewer may open it:
 *
 *   <MiniAppLinkCard link={readMiniAppLink(href, origin)} conversationId={id} fallback={<Preview />} />
 *
 * `useLinkedMiniApp(message)` names the mini app a message is nothing but
 * the link of, for a chat list's preview.
 *
 * `<MiniAppPicker>` is the store as a chat's picker: the mini app picked is
 * handed back for the chat to send (`miniAppMessage`).
 *
 * The page that runs a mini app is `/miniapps/<id>` (`./screen`), the staff
 * review `/admin/mini-apps`.
 */
export { MiniAppLinkCard, useLinkedMiniApp } from "./link-card";
export { MiniAppPicker } from "./store-picker";
