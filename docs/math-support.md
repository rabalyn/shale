# Math: which MathJax commands Shale draws

Obsidian draws math with MathJax (TeX input, the amsmath and amssymb packages loaded as its
[documentation](https://help.obsidian.md/Editing+and+formatting/Advanced+formatting+syntax#Math) says
and its MathJax TeX support list shows). Shale draws math itself (EDIT-047) and shows a formula it
cannot draw as code, with the reason (EDIT-049). This page is the list of the commands that notes written in
Obsidian use and how Shale stands with each (#779, EDIT-177, EDIT-197, EDIT-198; the counting tool is
`shale --math-report <vault>`, DEV-057, in a `--features bench` build).

Owner decision 2026-12-02: the commands are taken from the Obsidian and MathJax documentation and from common
practice, ranked by how likely a note is to use them, not by counts from a real vault. The ranking is an
estimate. The tool of DEV-057 still tells for a vault what is left.

Source column: **MJ** = the MathJax TeX support list (base, ams, boldsymbol, mathtools-free subset);
**Obs** = named or shown in Obsidian's math help; **Pr** = common practice in notes (Stack Exchange style TeX).

| Rank | Group | Commands | Source | Shale |
|---:|---|---|---|---|
| 1 | Equation environments and tags | `align`, `align*`, `gather`, `equation`, `split`, `multline`, `alignat`, `\tag`, `\nonumber`, `\notag` | MJ, Obs, Pr | drawn (EDIT-177) |
| 2 | Alphabets | `\boldsymbol`, `\bm`, `\pmb`, `\mathsf`, `\mathtt`, `\mathfrak`, `\mathscr`, `\mathnormal`, `\textbf`, `\textit`, `\textsf`, `\texttt`, `\emph`, `\textnormal` | MJ, Pr | drawn (EDIT-197) |
| 3 | Style switches | `\displaystyle`, `\textstyle`, `\scriptstyle`, `\scriptscriptstyle` | MJ, Pr | drawn (EDIT-197) |
| 4 | Sized delimiters | `\big`, `\Big`, `\bigg`, `\Bigg` with `l`, `r`, `m`; `\middle` | MJ, Obs, Pr | drawn (EDIT-197) |
| 5 | Over and under | `\overbrace`, `\underbrace`, `\overrightarrow`, `\overleftarrow`, `\overleftrightarrow`, `\underrightarrow` …, `\widehat`, `\widetilde`, `\xrightarrow` and kin, `\overset`, `\underset`, `\stackrel`, `\substack` | MJ, Pr | drawn (EDIT-198) |
| 6 | Negation and relations | `\not`, the `\n…` relations, `\leqslant`, `\geqslant`, `\leqq`, `\lesssim` … | MJ, Pr | drawn (EDIT-197) |
| 7 | Accents | `\acute`, `\grave`, `\breve`, `\mathring`, `\dddot` | MJ | drawn (EDIT-198) |
| 8 | Fractions | `\cfrac`, `\dbinom`, `\tbinom`, infix `\over`, `\atop`, `\choose` | MJ, Pr | drawn (EDIT-197) |
| 9 | Modular arithmetic | `\pmod`, `\bmod`, `\mod` | MJ, Pr | drawn (EDIT-197) |
| 10 | Arrays and matrices | `array` (with `\hline`, `\\[2pt]`), `Bmatrix`, `Vmatrix`, `smallmatrix`, `gathered`, `alignedat` | MJ, Pr | drawn (EDIT-197); column letters are read, every column is centred |
| 11 | Spaces | `\hspace`, `\kern`, `\mkern`, `\hskip`, `\enspace`, `\thinspace`, `\medspace`, `\thickspace`, `\negthinspace` … | MJ | drawn (EDIT-197) |
| 12 | Boxes and classes | `\phantom`, `\hphantom`, `\vphantom`, `\boxed`, `\mathbin`, `\mathrel`, `\mathord`, `\mathopen`, `\mathclose`, `\mathpunct`, `\mathstrut`, `\strut` | MJ, Pr | drawn (EDIT-197, EDIT-198) |
| 13 | Colour | `\color`, `\textcolor` | MJ, Obs, Pr | read; the text colour of the theme stays (EDIT-197) |
| 14 | Symbols | `\dagger`, `\ddagger`, `\checkmark`, `\imath`, `\jmath`, `\hslash`, `\sharp`, `\flat`, `\natural`, long arrows, harpoons, `\lesssim`, `\gtrsim`, `\sqsubseteq`, `\subsetneq`, `\asymp`, `\doteq`, `\triangleq`, `\bowtie`, box and circle operators, card suits, Hebrew letters, `\lVert`, `\rVert`, `\lbrack`, `\rbrack`, `\bigodot`, `\biguplus`, `\hom`, `\operatorname*` … | MJ, Pr | drawn (EDIT-197) |
| 15 | Labels | `\label` | MJ | read and left out (no equation numbers are drawn) |

## Not drawn, and why

| Commands | Why | What the note shows |
|---|---|---|
| `\cancel`, `\bcancel`, `\xcancel`, `\cancelto` | the layout draws glyphs and horizontal or vertical rules; a slanted line needs a new kind of item in the layout, the screen and PDF painters and the SVG writer | the formula as code, with the reason |
| `\mathop` (a body as a big operator with limits) | `Node::Op` has a name or one symbol; a general body with limits is a separate change. `\operatorname*{…}` covers the common use | as above |
| `\sideset` | rare; needs scripts on the four corners | as above |
| `\ce`, `\pu` (mhchem), `\href`, `\url`, `\require`, `\class`, `\style` | MathJax extensions, out of scope by design (#779) | as above |
| `\newcommand`, `\def`, `\let` | user macros are a second language; a note that uses them shows as code | as above |
| `\eqref`, `\ref`, `\tag` references | no equation numbers exist to refer to | as above |
| `\hdashline`, `\cline`, `\multicolumn`, `\rcases` | rare in notes | as above |
| `\verb`, `\unicode`, `\char`, `\raise`, `\lower`, `\rule`, `\smash`, `\mathllap` … | rare, low-level TeX | as above |

What is drawn approximately: colour is not drawn (the text colour of the theme is kept; the LaTeX export
passes `\color` through, so a PDF made with LaTeX has it); `array` columns are all centred (the column letters
`l`, `r`, `c`, the bars and `@{…}` are read and ignored, `\hline` draws no line); `\middle` and `\big…` pick the
nearest size of the font's delimiters, not a continuous size; `\phantom`, `\color` and `\label` leave nothing
on the page.
