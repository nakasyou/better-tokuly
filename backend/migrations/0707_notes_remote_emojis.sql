-- The custom emoji in the names of authors on other servers (`[{ name, url }]`):
-- clients draw `:name:` in a name with their pictures, through the image proxy.
ALTER TABLE note_remote_authors ADD COLUMN emojis jsonb NOT NULL DEFAULT '[]';
