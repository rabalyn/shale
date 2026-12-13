### Fixed

- Importing the TU Darmstadt templates (tuda-ci) from Settings → LaTeX no longer fails with "docstrip on tuda-ci.ins failed": the run that makes the class files now has a private, empty font cache and temporary folder of its own in the sandbox, which none of the imported files come from (#1292).
