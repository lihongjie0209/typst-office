// Demo helpers for memo.typ and metrics.typ. Each application owns its layout and rules.
#import "theme.typ": primary, ink

#let memo(title, body) = {
  set page(paper: "a4", margin: (x: 24mm, top: 32mm, bottom: 24mm), numbering: "1 / 1",
           header: align(left, text(10pt, fill: primary)[经营管理部 / 内部复核]))
  set text(lang: "zh", size: 12pt, fill: ink)
  set par(leading: 8pt, spacing: 13pt)
  set docx.par(widow-control: true)
  docx.par(keep-next: true, after: 14pt)[
    #text(20pt, weight: "bold", fill: primary)[#title]
  ]
  parbreak()
  body
}

// Keep the signature rows on the same page as the approval heading.
#let sign-off(roles) = {
  docx.par(keep-next: true, before: 18pt)[#text(fill: primary, weight: "bold")[审批记录]]
  set par(spacing: 20pt)
  for (i, role) in roles.enumerate() {
    parbreak()
    docx.par(keep-lines: true, keep-next: i < roles.len() - 1, before: 20pt)[
      #(role)　签名：　　　　　　日期：　　　年　　月　　日
    ]
  }
}

#let print-report(area, breaks: ()) = excel.print(
  paper: "a4", orientation: "landscape", area: area, repeat-rows: "1:1",
  margins: (left: 15mm, right: 15mm, top: 20mm, bottom: 20mm,
            header: 8mm, footer: 8mm),
  header: "&L经营管理部&R&A", footer: "&C第 &P 页 / 共 &N 页",
  row-breaks: breaks, center-horizontally: true,
)

#let by-region(sheet, source) = excel.pivot(
  sheet, source: source, rows: "区域", filter: "品类",
  values: (
    (field: "金额", aggregate: "sum", title: "销售总额"),
    (field: "金额", aggregate: "average", title: "订单均价"),
    (field: "成本", aggregate: "max", title: "最高成本"),
    (field: "成本", aggregate: "min", title: "最低成本"),
  ),
)
