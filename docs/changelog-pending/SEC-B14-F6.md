### Fixed

- A picture pasted from the clipboard is checked before Shale makes anything of it: a bitmap with more than 64 million pixels, one whose size overflows, or one whose data does not match its size is refused with "Could not paste the picture: …" instead of being copied and encoded (DEV-061).
