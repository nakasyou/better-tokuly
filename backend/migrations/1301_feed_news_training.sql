-- Readers who let their news clicks train the recommender (#889): off until
-- they turn it on, never for minors. Turning it off deletes the row, so an
-- export made afterwards leaves them out; turning it on again starts from
-- that moment (`tokuly news-training-export` takes clicks since `opted_in_at`).
CREATE TABLE news_training_opt_ins (
    user_id     uuid        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    opted_in_at timestamptz NOT NULL DEFAULT now()
);
