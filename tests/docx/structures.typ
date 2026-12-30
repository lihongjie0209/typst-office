#show "TEMPLATE": it => [替换#it]
TEMPLATE

#text(font: "Libertinus Serif", size: 14pt, fill: rgb("#2168ba"))[格式]
#underline[下划线]
#strike[删除线]

- 项目甲
  - 子项
- 项目乙

+ 步骤一
+ 步骤二

#table(
  columns: 3,
  table.cell(colspan: 2)[合并列], [尾列],
  table.cell(rowspan: 2)[合并行], [甲], [乙],
  [丙], [丁],
)
