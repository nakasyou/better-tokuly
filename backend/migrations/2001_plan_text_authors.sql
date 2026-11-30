-- Who wrote a plan's words, per field: everyone who ever set its title (with
-- the emoji) or its place (name and address), organizers who later lost the
-- role included. A fix of someone else's words does not make them the
-- fixer's, so it is a set, never the last editor. Read where those words would
-- leave the server: Tokuly Bot sends them to an AI service only with the
-- consent of every author (plans::assistant). An account deleted later stays
-- in it: its words are still there, and nobody can consent for it.
ALTER TABLE plans
    ADD COLUMN title_authors uuid[] NOT NULL DEFAULT '{}',
    ADD COLUMN place_authors uuid[] NOT NULL DEFAULT '{}';

-- Plans made before this was kept: any of their organizers may have written them.
UPDATE plans p
SET title_authors = o.ids,
    place_authors = CASE WHEN p.place_name <> '' OR p.place_address <> '' THEN o.ids ELSE '{}' END
FROM (
    SELECT p2.id, array_agg(DISTINCT organizer) AS ids
    FROM plans p2
    CROSS JOIN LATERAL (
        SELECT p2.host_id AS organizer
        UNION ALL
        SELECT c.user_id FROM plan_participants c WHERE c.plan_id = p2.id AND c.role IN (1, 2)
    ) organizers
    GROUP BY p2.id
) o
WHERE o.id = p.id;
