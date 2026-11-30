//! The frame around OAuth credentials at the HTTP edge.
//!
//! `oauth-as` mints codes and tokens as 64 hex characters; what applications
//! see is the same credential in our frame (`tkl_oat_…` and its checksum,
//! `secrets.rs`), so that core routes it to the token verifier and secret
//! scanners recognise a leaked one. Nothing here knows OAuth: a request's
//! credential parameters lose the frame on the way in, a response's
//! credentials get it on the way out. A credential that comes in without its
//! frame (or with a damaged one) reaches the library as a string it never
//! issued.
use url::form_urlencoded;

use crate::secrets::{self, SecretKind};

/// Stands in for a presented credential that is not one of ours: no
/// credential the library issues looks like this, so it finds nothing.
const NOT_A_CREDENTIAL: &str = "-";

/// The parameters of a token endpoint request that carry a credential.
const TOKEN_PARAMETERS: &[(&str, &[SecretKind])] =
    &[("code", &[SecretKind::Code]), ("refresh_token", &[SecretKind::Refresh]), ("device_code", &[SecretKind::Device])];

/// The revocation endpoint's `token`: an access or a refresh token.
const REVOCATION_PARAMETERS: &[(&str, &[SecretKind])] = &[("token", &[SecretKind::Access, SecretKind::Refresh])];

/// The members of a token or device authorization response that carry one.
const RESPONSE_MEMBERS: &[(&str, SecretKind)] = &[
    ("access_token", SecretKind::Access),
    ("refresh_token", SecretKind::Refresh),
    ("device_code", SecretKind::Device),
];

/// Which endpoint a request is for: what its credential parameters are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Endpoint {
    Token,
    Revocation,
    /// RFC 7662: its `token` is an access or a refresh token, as revocation's.
    Introspection,
    DeviceAuthorization,
}

impl Endpoint {
    fn parameters(self) -> &'static [(&'static str, &'static [SecretKind])] {
        match self {
            Self::Token => TOKEN_PARAMETERS,
            Self::Revocation | Self::Introspection => REVOCATION_PARAMETERS,
            Self::DeviceAuthorization => &[],
        }
    }
}

/// A parsed form, with its credentials out of the frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Form(Vec<(String, String)>);

impl Form {
    /// Parses an `application/x-www-form-urlencoded` body and takes the frame
    /// off the credentials `endpoint` reads. `None` when a parameter is
    /// repeated (RFC 6749 section 3.1 forbids it).
    pub(crate) fn incoming(endpoint: Endpoint, body: &[u8]) -> Option<Self> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (name, value) in form_urlencoded::parse(body) {
            if pairs.iter().any(|(seen, _)| *seen == name) {
                return None;
            }
            let value = match endpoint.parameters().iter().find(|(parameter, _)| *parameter == name) {
                Some((_, kinds)) => {
                    kinds.iter().find_map(|kind| secrets::unwrap(*kind, &value)).unwrap_or(NOT_A_CREDENTIAL).to_owned()
                }
                None => value.into_owned(),
            };
            pairs.push((name.into_owned(), value));
        }
        Some(Self(pairs))
    }

    /// A parameter's value (a credential without its frame).
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(parameter, _)| parameter == name)
            .map(|(_, value)| value.as_str())
            .filter(|v| !v.is_empty())
    }

    /// The form as the library reads it.
    pub(crate) fn encode(&self) -> Vec<u8> {
        form_urlencoded::Serializer::new(String::new()).extend_pairs(&self.0).finish().into_bytes()
    }
}

/// A successful JSON answer with its credentials in the frame. `None` when
/// a credential is not of the shape the frame holds: then nothing is sent.
pub(crate) fn outgoing(body: &[u8]) -> Option<Vec<u8>> {
    let mut document: serde_json::Value = serde_json::from_slice(body).ok()?;
    let members = document.as_object_mut()?;
    for (member, kind) in RESPONSE_MEMBERS {
        if let Some(value) = members.get_mut(*member) {
            let framed = secrets::wrap(*kind, value.as_str()?)?;
            *value = serde_json::Value::String(framed);
        }
    }
    serde_json::to_vec(&document).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn credential(n: u8) -> String {
        format!("{n:02x}").repeat(32)
    }

    #[test]
    fn credentials_lose_their_frame_on_the_way_in() {
        let (code, refresh) = (credential(1), credential(2));
        let body = format!(
            "grant_type=authorization_code&code={}&refresh_token={}&code_verifier=abc&client_id=app",
            secrets::wrap(SecretKind::Code, &code).unwrap(),
            secrets::wrap(SecretKind::Refresh, &refresh).unwrap(),
        );
        let form = Form::incoming(Endpoint::Token, body.as_bytes()).unwrap();
        assert_eq!(form.get("code"), Some(code.as_str()));
        assert_eq!(form.get("refresh_token"), Some(refresh.as_str()));
        assert_eq!(form.get("code_verifier"), Some("abc"), "other parameters pass untouched");
        assert_eq!(form.get("grant_type"), Some("authorization_code"));
        let again = Form::incoming(Endpoint::DeviceAuthorization, &form.encode()).unwrap();
        assert_eq!(again, form, "what the library gets is the same form");
    }

    #[test]
    fn a_credential_without_its_frame_is_nothing() {
        let code = credential(3);
        for presented in [
            code.clone(),
            secrets::wrap(SecretKind::Refresh, &code).unwrap(), // another kind's frame
            secrets::wrap(SecretKind::Code, &code).unwrap()[..70].to_owned(),
            "tkl_oac_".to_owned(),
        ] {
            let form = Form::incoming(Endpoint::Token, format!("code={presented}").as_bytes()).unwrap();
            assert_eq!(form.get("code"), Some(NOT_A_CREDENTIAL), "{presented}");
        }
    }

    #[test]
    fn the_revocation_endpoint_takes_either_token_and_nothing_else() {
        let (access, refresh) = (credential(4), credential(5));
        for (kind, inner) in [(SecretKind::Access, &access), (SecretKind::Refresh, &refresh)] {
            let body = format!("token={}", secrets::wrap(kind, inner).unwrap());
            assert_eq!(
                Form::incoming(Endpoint::Revocation, body.as_bytes()).unwrap().get("token"),
                Some(inner.as_str())
            );
        }
        let code = format!("token={}", secrets::wrap(SecretKind::Code, &access).unwrap());
        assert_eq!(Form::incoming(Endpoint::Revocation, code.as_bytes()).unwrap().get("token"), Some(NOT_A_CREDENTIAL));
        // The token endpoint has no `token` parameter: it passes untouched.
        assert_eq!(Form::incoming(Endpoint::Token, b"token=x").unwrap().get("token"), Some("x"));
    }

    #[test]
    fn repeated_parameters_are_refused() {
        assert_eq!(Form::incoming(Endpoint::Token, b"grant_type=a&grant_type=b"), None);
        assert!(Form::incoming(Endpoint::Token, b"").is_some());
    }

    #[test]
    fn credentials_get_their_frame_on_the_way_out() {
        let (access, refresh, device) = (credential(6), credential(7), credential(8));
        let body = json!({ "access_token": access, "token_type": "Bearer", "expires_in": 3600, "refresh_token": refresh, "scope": "chat:read" });
        let framed: serde_json::Value =
            serde_json::from_slice(&outgoing(body.to_string().as_bytes()).unwrap()).unwrap();
        assert_eq!(framed["access_token"], secrets::wrap(SecretKind::Access, &access).unwrap());
        assert_eq!(framed["refresh_token"], secrets::wrap(SecretKind::Refresh, &refresh).unwrap());
        assert_eq!((framed["token_type"].as_str(), framed["expires_in"].as_i64()), (Some("Bearer"), Some(3600)));

        let device_answer = json!({ "device_code": device, "user_code": "WDJB-MJHT", "interval": 5 });
        let framed: serde_json::Value =
            serde_json::from_slice(&outgoing(device_answer.to_string().as_bytes()).unwrap()).unwrap();
        assert_eq!(framed["device_code"], secrets::wrap(SecretKind::Device, &device).unwrap());
        assert_eq!(framed["user_code"], "WDJB-MJHT", "what a person types is not framed");
    }

    #[test]
    fn a_credential_of_another_shape_is_not_sent() {
        assert_eq!(outgoing(json!({ "access_token": "short" }).to_string().as_bytes()), None);
        assert_eq!(outgoing(json!({ "access_token": 42 }).to_string().as_bytes()), None);
        assert_eq!(outgoing(b"not json"), None);
    }
}
