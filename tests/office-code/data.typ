// Amounts in ten thousand yuan.
#let regions = (
  (name: "华东", sales: 120, cost: 72),
  (name: "华南", sales: 150, cost: 80),
)
#let total(key) = regions.map(r => r.at(key)).sum()
