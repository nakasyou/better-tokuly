-- More of an account elsewhere: its header image's address (shown only
-- through the image proxy), its profile fields (`[{ name, value }]`, plain
-- text) and the custom emoji its name, profile text and fields use
-- (`[{ name, url }]`, their pictures through the image proxy).
ALTER TABLE federation_remote_actors ADD COLUMN header_url text NOT NULL DEFAULT '';
ALTER TABLE federation_remote_actors ADD COLUMN fields jsonb NOT NULL DEFAULT '[]';
ALTER TABLE federation_remote_actors ADD COLUMN emojis jsonb NOT NULL DEFAULT '[]';
