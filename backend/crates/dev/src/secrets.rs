//! The secrets this domain hands out, and how to recognise them.
//!
//! Every secret has the shape `tkl_<kind>_<36 random base62><6 checksum>`:
//! a fixed prefix so that secret scanners (and people) recognise a leaked
//! Tokuly credential and what it is, about 214 bits of randomness, and a
//! CRC32 of everything before it, so a scanner can tell a real secret from
//! a lookalike — and the server can discard a mistyped one — without
//! asking the database.
//!
//! The four OAuth credentials (access and refresh tokens, authorization and
//! device codes) are minted by `oauth-as` as 64 hex characters: for them the
//! prefix and checksum are a frame around the library's credential, added
//! when it goes out ([`wrap`]) and checked and taken off when it comes back
//! ([`unwrap`]) by the HTTP edge (`oauth_edge.rs`).
//!
//! Only a keyed hash of a secret is stored (`Keys::token_hash`).
use tokuly_core::{api_tokens::API_TOKEN_PREFIX, ids::random_base62};

const RANDOM_CHARS: usize = 36;
const CHECKSUM_CHARS: usize = 6;

/// What a secret is for. The first three are bearer tokens for the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    /// Personal access token.
    Personal,
    /// Bot token.
    Bot,
    /// OAuth access token.
    Access,
    /// OAuth refresh token.
    Refresh,
    /// OAuth authorization code.
    Code,
    /// Device code of the device flow.
    Device,
    /// OAuth client secret.
    ClientSecret,
    /// Webhook signing secret.
    Webhook,
}

impl SecretKind {
    const ALL: [Self; 8] = [
        Self::Personal,
        Self::Bot,
        Self::Access,
        Self::Refresh,
        Self::Code,
        Self::Device,
        Self::ClientSecret,
        Self::Webhook,
    ];

    fn tag(self) -> &'static str {
        match self {
            Self::Personal => "pat",
            Self::Bot => "bot",
            Self::Access => "oat",
            Self::Refresh => "ort",
            Self::Code => "oac",
            Self::Device => "odc",
            Self::ClientSecret => "cs",
            Self::Webhook => "whs",
        }
    }

    pub fn prefix(self) -> String {
        format!("{API_TOKEN_PREFIX}{}_", self.tag())
    }

    /// Whether `oauth-as` mints the credential and this only frames it.
    pub fn is_oauth(self) -> bool {
        matches!(self, Self::Access | Self::Refresh | Self::Code | Self::Device)
    }

    /// Whether `body` is what goes between the prefix and the checksum.
    fn is_body(self, body: &str) -> bool {
        if self.is_oauth() {
            body.len() == OAUTH_CHARS && body.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        } else {
            body.len() == RANDOM_CHARS && body.bytes().all(|b| b.is_ascii_alphanumeric())
        }
    }
}

/// An `oauth-as` credential: 32 random bytes in lowercase hex.
const OAUTH_CHARS: usize = 64;

/// The CRC-32 (IEEE 802.3, the checksum GitHub-style tokens carry) of
/// `body` in base62, padded to [`CHECKSUM_CHARS`] (62⁶ > 2³²).
fn checksum(body: &str) -> String {
    format!("{:0>CHECKSUM_CHARS$}", base62::encode(crc32fast::hash(body.as_bytes())))
}

fn framed(kind: SecretKind, body: &str) -> String {
    let framed = format!("{}{body}", kind.prefix());
    let checksum = checksum(&framed);
    framed + &checksum
}

/// A new secret of a kind this domain mints. (The OAuth kinds are the
/// library's; for them this makes a lookalike, which only tests want.)
pub fn generate(kind: SecretKind) -> String {
    let body = if kind.is_oauth() { hex::encode(rand::random::<[u8; 32]>()) } else { random_base62(RANDOM_CHARS) };
    framed(kind, &body)
}

/// An `oauth-as` credential as it goes out: in the frame of `kind`. `None`
/// when it is not one (another kind, or not the library's 64 hex characters).
pub fn wrap(kind: SecretKind, credential: &str) -> Option<String> {
    (kind.is_oauth() && kind.is_body(credential)).then(|| framed(kind, credential))
}

/// The `oauth-as` credential inside a presented secret of `kind`; `None`
/// unless it is well formed and of exactly that kind.
pub fn unwrap(kind: SecretKind, secret: &str) -> Option<&str> {
    (kind.is_oauth() && is(secret, kind)).then(|| &secret[kind.prefix().len()..secret.len() - CHECKSUM_CHARS])
}

/// What kind of secret `secret` is, if it is well formed (prefix, length,
/// alphabet and checksum). Says nothing about whether it was ever issued.
pub fn kind_of(secret: &str) -> Option<SecretKind> {
    let kind = SecretKind::ALL.into_iter().find(|kind| secret.starts_with(&kind.prefix()))?;
    let rest = &secret[kind.prefix().len()..];
    if rest.len() < CHECKSUM_CHARS || !rest.is_char_boundary(rest.len() - CHECKSUM_CHARS) {
        return None;
    }
    let (body, sum) = rest.split_at(rest.len() - CHECKSUM_CHARS);
    (kind.is_body(body) && checksum(&secret[..secret.len() - CHECKSUM_CHARS]) == sum).then_some(kind)
}

/// Whether `secret` is a well-formed secret of exactly this kind.
pub fn is(secret: &str, kind: SecretKind) -> bool {
    kind_of(secret) == Some(kind)
}

/// What is shown of a secret after its creation: `tkl_pat_…x7Qd`.
pub fn hint(secret: &str) -> String {
    match kind_of(secret) {
        Some(kind) => format!("{}…{}", kind.prefix(), &secret[secret.len() - 4..]),
        None => String::new(),
    }
}

/// A code a person types on the device page: eight letters without vowels
/// (no accidental words) or look-alikes, shown as `BCDF-GHJK` (RFC 8628 §6.1).
pub fn generate_user_code() -> String {
    use rand::RngExt as _;
    const ALPHABET: &[u8; 20] = b"BCDFGHJKLMNPQRSTVWXZ";
    let mut rng = rand::rng();
    let code: String = (0..8).map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char).collect();
    format!("{}-{}", &code[..4], &code[4..])
}

/// A typed user code without the dash, spaces or case.
pub fn normalize_user_code(input: &str) -> String {
    input.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_keep_their_format() {
        // Computed by the hand-written encoder this replaced.
        assert_eq!(checksum("tkl_pat_000000000000000000000000000000000000"), "27O1m3");
        assert_eq!(checksum("tkl_bot_ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ"), "40xfTz");
        assert_eq!(checksum(""), "000000");
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32fast::hash(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32fast::hash(b""), 0);
    }

    #[test]
    fn generated_secrets_are_recognised_by_kind() {
        for kind in SecretKind::ALL {
            let secret = generate(kind);
            assert!(secret.starts_with("tkl_"), "{secret}");
            let body = if kind.is_oauth() { OAUTH_CHARS } else { RANDOM_CHARS };
            assert_eq!(secret.len(), kind.prefix().len() + body + CHECKSUM_CHARS);
            assert_eq!(kind_of(&secret), Some(kind));
            assert!(is(&secret, kind));
        }
        assert_ne!(generate(SecretKind::Personal), generate(SecretKind::Personal));
        assert!(generate(SecretKind::Personal).starts_with("tkl_pat_"));
        assert!(generate(SecretKind::Bot).starts_with("tkl_bot_"));
        assert!(!is(&generate(SecretKind::Refresh), SecretKind::Access));
    }

    #[test]
    fn a_damaged_secret_fails_its_checksum() {
        let secret = generate(SecretKind::Personal);
        let mut typo = secret.clone().into_bytes();
        let i = "tkl_pat_".len() + 3;
        typo[i] = if typo[i] == b'a' { b'b' } else { b'a' };
        assert_eq!(kind_of(std::str::from_utf8(&typo).unwrap()), None);
        assert_eq!(kind_of(&secret[..secret.len() - 1]), None);
        assert_eq!(kind_of(&format!("{secret}0")), None);
        assert_eq!(kind_of(&secret.replace("tkl_pat_", "tkl_bot_")), None, "the prefix is part of the checksum");
        for junk in [
            "",
            "tkl_",
            "tkl_pat_",
            "tkl_xyz_abc",
            "eyJhbGciOiJFZERTQSJ9.e30.sig",
            "tkl_pat_日本語日本語日本語日本語日本語日本語日本語",
        ] {
            assert_eq!(kind_of(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn oauth_credentials_are_framed_and_unframed_exactly() {
        let credential = "0123456789abcdef".repeat(4);
        for kind in [SecretKind::Access, SecretKind::Refresh, SecretKind::Code, SecretKind::Device] {
            let framed = wrap(kind, &credential).unwrap();
            assert!(framed.starts_with(&kind.prefix()));
            assert_eq!(kind_of(&framed), Some(kind));
            assert_eq!(unwrap(kind, &framed), Some(credential.as_str()));
            // The frame is required: the bare credential, another kind's frame or a typo is nothing.
            assert_eq!(unwrap(kind, &credential), None);
            let other = if kind == SecretKind::Access { SecretKind::Refresh } else { SecretKind::Access };
            assert_eq!(unwrap(other, &framed), None);
            let mut typo = framed.clone().into_bytes();
            let i = kind.prefix().len() + 5;
            typo[i] = if typo[i] == b'a' { b'b' } else { b'a' };
            assert_eq!(unwrap(kind, std::str::from_utf8(&typo).unwrap()), None);
        }
        // Only the library's shape is framed, and only for the OAuth kinds.
        assert_eq!(wrap(SecretKind::Access, &credential.to_uppercase()), None);
        assert_eq!(wrap(SecretKind::Access, &credential[..63]), None);
        assert_eq!(wrap(SecretKind::Personal, &credential), None);
        assert_eq!(unwrap(SecretKind::Personal, &generate(SecretKind::Personal)), None);
        // An access token of the old shape (36 base62) is not one any more.
        let old = framed(SecretKind::Access, &random_base62(RANDOM_CHARS));
        assert_eq!(kind_of(&old), None);
    }

    #[test]
    fn hints_show_the_kind_and_the_tail_only() {
        let secret = generate(SecretKind::Personal);
        let hint = hint(&secret);
        assert_eq!(hint, format!("tkl_pat_…{}", &secret[secret.len() - 4..]));
        assert_eq!(super::hint("nonsense"), "");
    }

    #[test]
    fn user_codes_are_typed_forgivingly() {
        let code = generate_user_code();
        assert_eq!(code.len(), 9);
        assert_eq!(&code[4..5], "-");
        assert!(code.replace('-', "").bytes().all(|b| b"BCDFGHJKLMNPQRSTVWXZ".contains(&b)));
        assert_eq!(normalize_user_code(&code.to_lowercase().replace('-', " ")), code.replace('-', ""));
    }
}
