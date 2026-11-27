// A stand-in slides template written for the prototype (ADR-0053): a 16:9 page, a heading of level 2 is one slide.
#let slides(title: "", author: "", institute: "", date: none, lang: "en", doc) = {
  set document(title: title, author: author)
  set page(paper: "presentation-16-9", margin: 1.5cm, numbering: "1")
  set text(lang: lang, size: 20pt)
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    align(horizon, text(30pt, weight: "bold", it))
  }
  show heading.where(level: 2): it => {
    pagebreak(weak: true)
    text(26pt, weight: "bold", it)
    v(0.5em)
  }
  align(center + horizon)[
    #text(34pt, weight: "bold", title) \ \
    #author \
    #institute \
    #if date != none [#if type(date) == datetime [#date.display("[year]-[month]-[day]")] else [#date]]
  ]
  doc
}
