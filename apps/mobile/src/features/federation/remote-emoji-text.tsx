import { splitEmojiText } from "@tokuly/core/emoji";
import type { ReactNode } from "react";
import { Image } from "react-native";

/** A custom emoji of another server, as the API hands it out (its picture through the image proxy). */
export interface RemoteEmojiPicture {
  name: string;
  image?: { url: string };
}

/**
 * Text from another server (a name, a profile line) with the `:shortcode:`s
 * of that server's own emoji drawn as their pictures, for inside a
 * `<Text>`; anything else stays as written. This server's catalogue is not
 * consulted (the same code means another emoji there).
 */
export function remoteEmojiText(
  text: string,
  emojis: RemoteEmojiPicture[],
  size: number,
): ReactNode[] | string {
  if (!text.includes(":") || emojis.length === 0) return text;
  const pictures = new Map(
    emojis.flatMap((emoji) =>
      emoji.image?.url ? [[emoji.name.toLowerCase(), emoji.image.url] as const] : [],
    ),
  );
  return splitEmojiText(text, (name) => pictures.has(name)).map((segment, index) =>
    segment.kind === "text" ? (
      segment.text
    ) : (
      <Image
        key={index}
        accessibilityLabel={segment.raw}
        source={{ uri: pictures.get(segment.name) }}
        style={{ width: size, height: size }}
      />
    ),
  );
}
