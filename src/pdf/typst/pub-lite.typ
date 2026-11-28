// A stand-in article template written for the prototype (ADR-0053).
#let article(title: "", authors: (), abstract: "", date: none, lang: "en", doc) = {
  set document(title: title, author: authors)
  set page(paper: "a4", margin: 2.5cm, numbering: "1")
  set text(lang: lang, size: 10.5pt)
  set par(justify: true)
  set heading(numbering: "1.1")
  set math.equation(numbering: "(1)")
  align(center)[
    #text(17pt, weight: "bold", title) \
    #authors.join(", ") \
    #if date != none [#if type(date) == datetime [#date.display("[year]-[month]-[day]")] else [#date]]
  ]
  if abstract != "" [
    #align(center)[#block(width: 80%)[*Abstract.* #abstract]]
  ]
  doc
}
