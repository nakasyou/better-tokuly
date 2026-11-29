-- What a person let an application do: `oauth-as`'s consent records
-- (`oauth_store.rs`), taking the place of `dev_authorizations`. The library
-- keeps one live record per application and person, widens it when more is
-- granted and withdraws it with everything issued under it.
--
-- `client_id` and `subject` are the application's and the person's IDs as
-- the library holds them (text); the record is its own JSON (no secret in
-- it). The last three columns are Tokuly's.
CREATE TABLE dev_oauth_consents (
    consent_id    text        PRIMARY KEY,
    client_id     text        NOT NULL,
    subject       text        NOT NULL,
    granted_at_ns bigint      NOT NULL,
    record        jsonb       NOT NULL,
    -- Lists and the API token verifier know an authorization by this (time ordered).
    listed_id     uuid        NOT NULL UNIQUE DEFAULT uuidv7(),
    last_used_at  timestamptz,
    -- When the person was told about the application (once).
    noticed_at    timestamptz
);
CREATE INDEX dev_oauth_consents_pair ON dev_oauth_consents (client_id, subject, granted_at_ns DESC);
CREATE INDEX dev_oauth_consents_subject ON dev_oauth_consents (subject, listed_id DESC);
CREATE INDEX dev_oauth_consents_activity ON dev_oauth_consents (client_id, last_used_at DESC NULLS LAST, listed_id DESC);

-- Every authorization so far, as the record the library would have written.
INSERT INTO dev_oauth_consents (consent_id, client_id, subject, granted_at_ns, record, listed_id, last_used_at, noticed_at)
SELECT replace(a.id::text, '-', ''), a.app_id::text, a.user_id::text,
       (floor(extract(epoch FROM a.created_at)) * 1000000000 + extract(microseconds FROM a.created_at)::bigint % 1000000 * 1000)::bigint,
       jsonb_build_object(
           'consent_id', replace(a.id::text, '-', ''),
           'client_id', a.app_id::text,
           'subject', a.user_id::text,
           'scope', array_to_string(a.scopes, ' '),
           'resource', '[]'::jsonb,
           'granted_at', jsonb_build_object(
               'secs_since_epoch', floor(extract(epoch FROM a.created_at))::bigint,
               'nanos_since_epoch', extract(microseconds FROM a.created_at)::bigint % 1000000 * 1000),
           'authentication', NULL),
       a.id, a.last_used_at, a.created_at
FROM dev_authorizations a;

DROP TABLE dev_authorizations;
