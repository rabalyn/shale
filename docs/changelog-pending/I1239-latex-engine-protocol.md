## LaTeX as an add-on (#1239)

### Internal

- The messages between Shale and engine add-ons learn what a LaTeX compile needs: engines that accept LaTeX, the TeX folders and run limits of a compile, the number of runs, the log and the name of a missing file in the answer. Typst add-ons work as before; nothing uses this yet.
