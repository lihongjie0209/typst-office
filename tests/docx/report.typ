#set text(lang: "zh")
= 实验报告 <report>

#context [输出目标#target()]

样本 *重点* 与 _斜体_。#("A & B < C > D")
#link("https://example.org/?a=1&b=2")[地址]

#let count = 3
#for i in range(count) [记录#i#linebreak()]

#pagebreak()
== 附录

#context [共#query(heading).len()个标题]
