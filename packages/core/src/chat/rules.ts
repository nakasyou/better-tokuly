import * as v from "valibot";

/**
 * The rules of a group's forms as they check them before sending: the
 * server's (chat `content.rs`, `conversations.rs`, `members.rs`), with its
 * reasons as the messages; chat's proto has none of these. Lengths count
 * code points, as the server does.
 */

export const GROUP_NAME_MAX = 50;

const chars = (text: string) => Array.from(text).length;

/**
 * Rust's `str::trim`: Unicode `White_Space` at both ends. (JavaScript's
 * `trim` also strips U+FEFF, which the server keeps.)
 */
const serverTrim = (text: string) => text.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");

/** A group name as stored: 1–50 characters once trimmed, no control characters. */
export const groupNameRule = v.pipe(
  v.string(),
  v.transform(serverTrim),
  v.check(
    (name) => chars(name) >= 1 && chars(name) <= GROUP_NAME_MAX && !/\p{Cc}/u.test(name),
    "GROUP_NAME_INVALID",
  ),
);

/**
 * The people to add to a group: at least one, and no more than `room` (the
 * places left: `max_group_members` less the members it has, or less the
 * creator for a new group).
 */
export function groupMembersRule<Person>(room: number) {
  return v.pipe(
    v.array(v.custom<Person>(() => true)),
    v.minLength(1, "NO_MEMBERS"),
    v.maxLength(Math.max(room, 0), "TOO_MANY_MEMBERS"),
  );
}
