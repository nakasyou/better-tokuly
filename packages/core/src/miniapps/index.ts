/**
 * Mini-app logic every host app shares (`docs/miniapps.md`): query keys and
 * options, the address of a mini app inside Tokuly and of a card that opens
 * it, what a bridge call needs before it may run, and a person as a mini app
 * sees them. The frame, the bridge's transport and the sheets stay in each app.
 */

export {
  admit,
  cardMessage,
  HAND_OVER_TIMEOUT_MS,
  type MiniAppLink,
  miniAppHref,
  miniAppLinkAlone,
  miniAppMessage,
  nextStep,
  opening,
  personOf,
  QUIET_AFTER_NO_MS,
  readMiniAppLink,
  requestSignIn,
  type SignInAnswer,
  type Step,
} from "./model";
export { miniAppKeys, miniAppQueries } from "./queries";
