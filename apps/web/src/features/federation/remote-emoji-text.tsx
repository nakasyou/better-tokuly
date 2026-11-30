import { splitEmojiText } from "@tokuly/core/emoji";
import { Fragment } from "react";

/** A custom emoji of another server, as the API hands it out (its picture through the image proxy). */
export interface RemoteEmojiPicture {
  name: string;
  image?: { url: string };
}

/**
 * Text from another server (a name, a profile line) with the `:shortcode:`s
 * of that server's own emoji drawn as their pictures, inline at text height.
 * Anything else stays text, never markup; this server's own catalogue is
 * not consulted (the same code means another emoji there).
 */
export function RemoteEmojiText({ text, emojis }: { text: string; emojis: RemoteEmojiPicture[] }) {
  if (!text.includes(":") || emojis.length === 0) return text;
  const pictures = new Map(
    emojis.flatMap((emoji) =>
      emoji.image?.url ? [[emoji.name.toLowerCase(), emoji.image.url] as const] : [],
    ),
  );
  let offset = 0;
  return splitEmojiText(text, (name) => pictures.has(name)).map((segment) => {
    const key = offset;
    offset += segment.kind === "text" ? segment.text.length : segment.raw.length;
    if (segment.kind === "text") return <Fragment key={key}>{segment.text}</Fragment>;
    return (
      <img
        key={key}
        src={pictures.get(segment.name)}
        alt={segment.raw}
        title={segment.raw}
        loading="lazy"
        className="inline-block h-[1.25em] w-auto max-w-[3em] align-[-0.25em]"
      />
    );
  });
}
