-- One consent per application and person, held by the database as well as
-- by the store's lock (`compare_and_swap_consent`). The rows moved from
-- `dev_authorizations` were unique per pair already.
DROP INDEX dev_oauth_consents_pair;
CREATE UNIQUE INDEX dev_oauth_consents_one_per_pair ON dev_oauth_consents (client_id, subject);
