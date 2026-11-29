-- What a person lets Tokuly Bot use when it answers them (chat.v1.BotTool):
-- a row per tool they turned on; none until they do.
CREATE TABLE chat_bot_tool_consents (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- chat.v1.BotTool
    tool       smallint    NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, tool)
);
