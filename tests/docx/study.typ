#set page(paper: "a4", margin: 25mm)
#set text(lang: "zh", size: 12pt)
#set heading(numbering: "1.1")
= 实验结果 <results>
#let n = 3
共 #n 组。*重点*、_斜体_、#link("https://typst.app")[网站]。#footnote[样本说明。]
+ 第一步
+ 第二步
  - 复核

#figure(table(columns: 2, table.header([项目], [数量]), [甲], [3]), caption: [样本数量]) <tab>
见 @tab 和 @results。

$ x^2 + frac(a,b) = 1 $

#pagebreak()
== 附录
#for i in range(n) [记录 #i #linebreak()]
