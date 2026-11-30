//! A verified sign-in for a mini app's server (`docs/miniapps.md`, #916): a
//! one-time authorization code the page receives through the bridge
//! (`StartMiniAppSignIn`) and the mini app's server redeems at the token
//! endpoint with its PKCE verifier and client secret, then learns who signed
//! in by introspecting the token (RFC 7662): the person's ID for that mini
//! app, never a Tokuly ID (`oauth_http::introspect`).

/// The scope of a sign-in: it opens no Tokuly API (the API token verifier
/// refuses it), it only says who the person is to this mini app.
pub(crate) const SIGN_IN_SCOPE: &str = "miniapp:account";

/// Whether `challenge` is an RFC 7636 `S256` challenge: the unpadded
/// base64url of a SHA-256 digest (43 characters of the base64url alphabet).
pub(crate) fn is_s256_challenge(challenge: &str) -> bool {
    challenge.len() == 43 && challenge.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_s256_challenge_is_taken() {
        // RFC 7636 appendix B.
        assert!(is_s256_challenge("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
        for bad in [
            "",
            "plain-verifier",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-c",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw+cM",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM=",
        ] {
            assert!(!is_s256_challenge(bad), "{bad:?}");
        }
    }
}
