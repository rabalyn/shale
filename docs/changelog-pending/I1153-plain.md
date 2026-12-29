### Changed

- **XWiki pages: captions and the attachment list are plain text** that works on every XWiki. A captioned picture is the image with an italic caption below it in one group, and `xwiki-attachments: true` writes a bulleted list of links to the files attached to the page, instead of the `figure` and `attachments` macros that a default XWiki 18.4 does not have and shows as "Unknown macro". The child list stays the `children` macro of the default flavor (XWIKI-078, XWIKI-087, XWIKI-089, XWIKI-090, #1153).
