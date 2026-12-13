### Fixed

- **The chat box no longer jumps while you type, and a long line wraps** (CHAT-546, CHAT-547, #1298): with a `[[link]]` to a file in the text, the chip line under the box went for one frame at every key, so the box shrank and the room view jumped; its links are now resolved in the frame the text changed. A long line in the box breaks into rows at the width of the box, and the box grows with them up to six rows, then it scrolls.
