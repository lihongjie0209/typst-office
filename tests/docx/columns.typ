#set page(columns: 2, margin: 54pt)
#set columns(gutter: 20pt)

= First column
This paragraph stays in the first column.

#colbreak()
= Second column
The next paragraph starts after an explicit column break.

#docx.textbox(width: 160pt, height: 45pt, x: 0pt, y: 120pt)[
  *Editable callout* #linebreak()
  Double-click to edit.
]
