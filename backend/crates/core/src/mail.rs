//! Outgoing email over SMTP (Mailpit in development).
use lettre::{
    Address, AsyncSmtpTransport, AsyncTransport as _, Message, Tokio1Executor,
    message::{Mailbox, MultiPart},
};

use crate::error::{AppError, AppResult};

/// Longest address a mail can be sent to: RFC 5321 allows 256 octets for
/// the path, angle brackets included.
const MAX_ADDRESS_LEN: usize = 254;

/// The address an account can be mailed at, as it is stored: trimmed and
/// lowercased. The syntax (RFC 5321/5322 local part, host name labels) is
/// lettre's [`Address`], so whatever is accepted here can be sent to. On
/// top of it, our rules: the address is ASCII (anything else needs SMTPUTF8
/// from every relay on the way) and its domain is a host name on the
/// internet, not an IP literal or a name without a dot (`localhost`).
pub fn account_address(input: &str) -> Option<String> {
    let address = input.trim().to_ascii_lowercase();
    if address.len() > MAX_ADDRESS_LEN || !address.is_ascii() {
        return None;
    }
    let parsed: Address = address.parse().ok()?;
    let domain = parsed.domain();
    let host_name = domain.contains('.') && !domain.starts_with('[') && domain.parse::<std::net::IpAddr>().is_err();
    host_name.then_some(address)
}

#[derive(Clone)]
pub struct Mailer {
    transport: Option<AsyncSmtpTransport<Tokio1Executor>>,
    from: Mailbox,
}

impl Mailer {
    /// `smtp_url` empty disables sending; mails are logged instead.
    pub fn new(smtp_url: &str, from: &str) -> anyhow::Result<Self> {
        let from: Mailbox =
            from.parse().map_err(|e| anyhow::anyhow!("TOKULY_MAIL_FROM is not a valid mailbox: {e}"))?;
        let transport = if smtp_url.is_empty() {
            None
        } else {
            Some(
                AsyncSmtpTransport::<Tokio1Executor>::from_url(smtp_url)
                    .map_err(|e| anyhow::anyhow!("TOKULY_SMTP_URL is invalid: {e}"))?
                    .build(),
            )
        };
        Ok(Self { transport, from })
    }

    pub fn enabled(&self) -> bool {
        self.transport.is_some()
    }

    /// Sends a mail with both plain-text and HTML bodies.
    pub async fn send(&self, to: &str, subject: &str, text: &str, html: &str) -> AppResult<()> {
        let Some(transport) = &self.transport else {
            tracing::info!(to, subject, body = text, "mail delivery disabled; message logged");
            return Ok(());
        };
        let to: Mailbox = to.parse().map_err(|_| AppError::invalid("INVALID_EMAIL", "invalid email address"))?;
        let message = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(subject)
            .multipart(MultiPart::alternative_plain_html(text.to_owned(), html.to_owned()))
            .map_err(|e| AppError::internal(anyhow::anyhow!("mail build: {e}")))?;
        transport.send(message).await.map_err(|e| AppError::internal(anyhow::anyhow!("mail send: {e}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_addresses_are_lowercased_and_trimmed() {
        assert_eq!(account_address(" Foo@Example.COM ").as_deref(), Some("foo@example.com"));
        for good in ["a.b+tag@mail.example.jp", "o'neil@example.com", "\"a b\"@example.com", "x@a-b.example"] {
            assert_eq!(account_address(good).as_deref(), Some(good), "{good}");
        }
    }

    #[test]
    fn addresses_mail_cannot_be_sent_to_are_refused() {
        let long_local = format!("{}@example.com", "a".repeat(65));
        let long = format!("{}@{}.com", "a".repeat(64), "b".repeat(186));
        for bad in [
            "",
            "foo",
            "foo@",
            "@example.com",
            "a b@example.com",
            "foo@.com",
            "foo@example.com.",
            // The syntax lettre checks and a hand-written test let through.
            ".foo@example.com",
            "foo.@example.com",
            "fo..o@example.com",
            "a(b)@example.com",
            "a,b@example.com",
            "a<b>@example.com",
            "foo@-example.com",
            "foo@example-.com",
            "foo@exa..mple.com",
            long_local.as_str(),
            long.as_str(),
            // Our rules on top of the syntax.
            "foo@example",
            "foo@localhost",
            "foo@[127.0.0.1]",
            "foo@127.0.0.1",
            "foo@[IPv6:::1]",
            "ふー@example.com",
            "foo@例え.jp",
        ] {
            assert_eq!(account_address(bad), None, "{bad} should be refused");
        }
    }
}
