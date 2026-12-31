// A source-defined chart mark used as the floating picture in memo.typ.
#import "theme.typ": primary, tint
#set page(width: 72pt, height: 72pt, margin: 0pt, fill: tint)
#for (i, h) in (17pt, 32pt, 24pt, 46pt).enumerate() {
  place(left + top, dx: 10pt + 14pt * i, dy: 58pt - h,
        rect(width: 10pt, height: h, fill: primary))
}
