import { create, notes } from "@tokuly/api";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { NoteRichText } from "./rich-text";

// This server's emoji, drawn by `EmojiText` from its catalogue: marked, so a test sees where it is used.
vi.mock("#/features/emoji", () => ({
  EmojiText: ({ text }: { text: string }) => <mark data-local-emoji>{text}</mark>,
}));

/** A note whose text is `:party:` as typed, then a custom emoji without a picture. */
function note(remote: boolean) {
  return create(notes.NoteSchema, {
    text: ":party: :blobcat:",
    remote: remote ? { address: "@alice@m.example" } : undefined,
    body: {
      blocks: [
        {
          block: {
            case: "paragraph",
            value: {
              inlines: [
                { inline: { case: "text", value: ":party: " } },
                { inline: { case: "emoji", value: { name: "blobcat" } } },
              ],
            },
          },
        },
      ],
    },
  });
}

describe("NoteRichText", () => {
  it("draws `:name:` with this server's emoji in a note of this server", () => {
    const html = renderToStaticMarkup(<NoteRichText note={note(false)} />);
    expect(html.match(/data-local-emoji/g)).toHaveLength(2);
  });

  it("never draws a note from another server with this server's emoji", () => {
    const html = renderToStaticMarkup(<NoteRichText note={note(true)} />);
    expect(html).not.toContain("data-local-emoji");
    expect(html).toContain(":party:");
    expect(html).toContain(":blobcat:");
  });
});
