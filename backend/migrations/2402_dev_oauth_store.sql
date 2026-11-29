-- The records of the OAuth authorization server (`oauth-as`), as its
-- `Storage` trait asks for them (crates/dev/src/oauth_store.rs).
--
-- A row holding a credential is keyed by the keyed hash of that credential
-- (`Keys::token_hash`) and carries the whole record sealed (`Keys::seal`),
-- since a record can hold other credentials too (a spent code remembers the
-- tokens it bought). The plain columns are what the cascades, the sweep and
-- the revocation barriers select on. Times are nanoseconds since the epoch,
-- exactly as the records carry them, because a barrier compares instants.

-- Clients hold no secret (a client secret is stored as its hash).
CREATE TABLE dev_oauth_clients (
    client_id text  PRIMARY KEY,
    record    jsonb NOT NULL
);

CREATE TABLE dev_oauth_device_grants (
    code_hash        text   PRIMARY KEY,
    -- The normalized user code, hashed the same way: what a person types.
    user_code_hash   text   NOT NULL UNIQUE,
    client_id        text   NOT NULL,
    approved_subject text,
    expires_at_ns    bigint NOT NULL,
    sealed           bytea  NOT NULL
);
CREATE INDEX dev_oauth_device_grants_client ON dev_oauth_device_grants (client_id, approved_subject);
CREATE INDEX dev_oauth_device_grants_expiry ON dev_oauth_device_grants (expires_at_ns);

CREATE TABLE dev_oauth_codes (
    code_hash     text   PRIMARY KEY,
    client_id     text   NOT NULL,
    subject       text   NOT NULL,
    expires_at_ns bigint NOT NULL,
    sealed        bytea  NOT NULL
);
CREATE INDEX dev_oauth_codes_client ON dev_oauth_codes (client_id, subject);
CREATE INDEX dev_oauth_codes_expiry ON dev_oauth_codes (expires_at_ns);

CREATE TABLE dev_oauth_access_tokens (
    token_hash    text   PRIMARY KEY,
    client_id     text   NOT NULL,
    subject       text,
    family_id     text,
    expires_at_ns bigint NOT NULL,
    sealed        bytea  NOT NULL
);
CREATE INDEX dev_oauth_access_tokens_client ON dev_oauth_access_tokens (client_id, subject);
CREATE INDEX dev_oauth_access_tokens_family ON dev_oauth_access_tokens (family_id) WHERE family_id IS NOT NULL;
CREATE INDEX dev_oauth_access_tokens_expiry ON dev_oauth_access_tokens (expires_at_ns);

CREATE TABLE dev_oauth_refresh_tokens (
    token_hash    text   PRIMARY KEY,
    client_id     text   NOT NULL,
    subject       text,
    family_id     text   NOT NULL,
    -- NULL: the chain has no absolute lifetime.
    expires_at_ns bigint,
    sealed        bytea  NOT NULL
);
CREATE INDEX dev_oauth_refresh_tokens_client ON dev_oauth_refresh_tokens (client_id, subject);
CREATE INDEX dev_oauth_refresh_tokens_family ON dev_oauth_refresh_tokens (family_id);
CREATE INDEX dev_oauth_refresh_tokens_expiry ON dev_oauth_refresh_tokens (expires_at_ns) WHERE expires_at_ns IS NOT NULL;

-- What a revocation removed, so that a write already in flight when it ran
-- is refused rather than bringing it back (`oauth_as::store::RevocationBarrier`).
-- An identifier that does not apply is '', never NULL, so the unique key works.
CREATE TABLE dev_oauth_revocation_barriers (
    scope          text   NOT NULL CHECK (scope IN ('client', 'family', 'consent')),
    client_id      text   NOT NULL DEFAULT '',
    family_id      text   NOT NULL DEFAULT '',
    subject        text   NOT NULL DEFAULT '',
    recorded_at_ns bigint NOT NULL,
    expires_at_ns  bigint NOT NULL,
    UNIQUE (scope, client_id, family_id, subject),
    CHECK (scope <> 'client' OR client_id <> ''),
    CHECK (scope <> 'family' OR family_id <> ''),
    CHECK (scope <> 'consent' OR (client_id <> '' AND subject <> ''))
);
CREATE INDEX dev_oauth_revocation_barriers_expiry ON dev_oauth_revocation_barriers (expires_at_ns);
