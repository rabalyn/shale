// A stand-in thesis template written for the prototype (ADR-0053): the shape of a Typst Universe thesis
// template (a function that takes the properties as named arguments and the document last), not a copy of one.
#let thesis(title: "", author: "", matriculation: "", supervisors: (), faculty: "", degree: "", date: none, lang: "en", doc) = {
  set document(title: title, author: author)
  set page(paper: "a4", margin: (x: 3cm, y: 2.5cm), numbering: "1")
  set text(lang: lang, size: 11pt)
  set par(justify: true)
  set heading(numbering: "1.1")
  set math.equation(numbering: "(1)")
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    v(1.5cm)
    text(18pt, weight: "bold", it)
    v(0.8cm)
  }
  align(center + horizon)[
    #text(22pt, weight: "bold", title) \ \
    #author \
    #if matriculation != "" [Matr. #matriculation \ ]
    #if degree != "" [#degree \ ]
    #if faculty != "" [#faculty \ ]
    #if supervisors.len() > 0 [#supervisors.join(", ") \ ]
    #if date != none [#if type(date) == datetime [#date.display("[year]-[month]-[day]")] else [#date]]
  ]
  pagebreak()
  outline()
  doc
}
