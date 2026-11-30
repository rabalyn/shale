### Security

- **A chat file is limited while it downloads**: Shale no longer lets the SDK read the whole body of a Matrix picture, file, thumbnail or avatar into memory before checking its size. The answer is read in pieces; a length over the limit is refused at once, and the download stops as soon as more bytes than the limit have come, even when the server sent no length or a wrong one. An encrypted file is decrypted only after it passed the limit, and the automatic archive reads no more than the size its message claims (SEC-059).
