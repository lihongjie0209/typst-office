// Scroll to page 32, then change the final paragraph and save.
#set page(width: 160mm, height: 160mm, margin: 18mm)
#for i in range(1, 32) [
  = Chapter #i
  Summary for chapter #i.
  #pagebreak()
]
= Chapter 32
The final paragraph.
