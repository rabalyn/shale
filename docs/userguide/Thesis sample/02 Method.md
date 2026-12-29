---
title: Method
created: 2026-11-26T15:24:01+01:00
---
# Method {#sec:method}

## Task and participants {#sec:task}

Five writers took part. Each of them wrote the same text of 600 words twice, once in plain notes in a vault and once in a word processor, with a week between the two sittings. Half of the writers started with the notes and the other half with the word processor, so that practice does not favour one of them. The writers are called Writer 1 to Writer 5 here, and the numbers are invented.

## Measure {#sec:measure}

The writing speed in @abbr:wpm is the number of words $w$ that a writer finished divided by the time $t$ in minutes that it took:

$$ v = \frac{w}{t} $$ {#eq:speed}

For each condition $c$ (plain notes or word processor) and the $n$ writers, the mean and the standard deviation of the speeds $v_{c,i}$ are worked out as in @eq:stats, which has two lines but one number.

$$
\begin{aligned}
\bar v_c &= \frac{1}{n} \sum_{i=1}^{n} v_{c,i} \\
s_c &= \sqrt{\frac{1}{n-1} \sum_{i=1}^{n} \left( v_{c,i} - \bar v_c \right)^2}
\end{aligned}
$$ {#eq:stats}

> **How this was written.** A display formula is written between two lines of dollar signs, and it gets its label after the closing dollar signs: `{#eq:speed}`. A formula inside a line, such as $w$ and $t$ above, has no number. The number stands at the right margin, and a display of several lines, as the second one, has one number. To write a formula with a preview and the symbols at hand, use the formula builder of the thesis bar.

## Limits {#sec:limits}

Five writers and two sittings each are far too few for any statement. The design also leaves out what makes thesis writing hard: the weeks, the sources and the revisions. The measure of @sec:measure is therefore only an example of a number that a chapter of results can report.
