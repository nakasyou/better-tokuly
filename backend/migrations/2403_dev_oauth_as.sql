-- OAuth on `oauth-as` (#720): its store (2402) holds the tokens from here on.
--
-- The tokens of the hand-written server go: applications ask their users
-- again (the authorizations in `dev_authorizations` stay, so the consent
-- screen shows them as granted already).
DROP TABLE dev_oauth_tokens;

-- When the grant behind a token was made: what `tokuly sessions revoke-all`
-- selects on. 0 (the epoch) for a row written before, which every
-- revocation covers.
ALTER TABLE dev_oauth_access_tokens ADD COLUMN granted_at_ns bigint NOT NULL DEFAULT 0;
ALTER TABLE dev_oauth_refresh_tokens ADD COLUMN granted_at_ns bigint NOT NULL DEFAULT 0;

-- The session that approved an authorization code or a device: the code buys
-- nothing once that session is revoked (signed out everywhere, say).
CREATE TABLE dev_oauth_approvals (
    -- Keys::token_hash of the code or the device code.
    credential_hash text        PRIMARY KEY,
    session_id      uuid        NOT NULL,
    expires_at      timestamptz NOT NULL
);
CREATE INDEX dev_oauth_approvals_expiry ON dev_oauth_approvals (expires_at);
