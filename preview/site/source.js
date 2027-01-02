// Bound both the source buffer and the number of interactive DOM nodes.
const maxChars = 1024 * 1024
const maxLines = 5000

function clickColumn(event, code) {
  if (!event.detail) return 1 // Keyboard activation.
  const {clientX: x, clientY: y} = event
  const caret = document.caretPositionFromPoint?.(x, y)
  const range = caret ? null : document.caretRangeFromPoint?.(x, y)
  const node = caret?.offsetNode ?? range?.startContainer
  if (!node || node !== code.firstChild || node.nodeType !== Node.TEXT_NODE) return 1
  const offset = caret?.offset ?? range.startOffset
  // DOM offsets count UTF-16 code units. Source columns count Unicode scalars.
  return Array.from(node.data.slice(0, offset)).length + 1
}

export function attachSource(view, stage) {
  const layout = stage.parentElement
  const panel = document.createElement('aside')
  panel.className = 'typst-source'
  panel.setAttribute('aria-label', 'Typst 源码')
  panel.hidden = true
  const bar = document.createElement('div')
  const toggle = document.createElement('button')
  toggle.type = 'button'
  toggle.textContent = '源码'
  toggle.setAttribute('aria-expanded', 'true')
  const picker = document.createElement('select')
  picker.setAttribute('aria-label', '源码文件')
  const lines = document.createElement('div')
  lines.className = 'source-lines'
  const status = document.createElement('div')
  status.setAttribute('role', 'status')
  bar.append(toggle, picker)
  panel.append(bar, lines, status)
  stage.before(panel)

  let sources = new Map()
  let active, rendered, selected, revision = 0

  function select(row) {
    selected?.removeAttribute('aria-current')
    selected = row
    selected?.setAttribute('aria-current', 'true')
    status.textContent = row ? '第 ' + row.dataset.line + ' 行' : ''
  }

  function render() {
    const file = picker.value
    const text = sources.get(file)
    if (file === active && text === rendered) return
    const same = active === file
    const top = same ? lines.scrollTop : 0
    const left = same ? lines.scrollLeft : 0
    const line = same && selected?.dataset.line
    active = file
    rendered = text
    lines.replaceChildren()
    select(null)
    if (text === undefined) return
    const rows = text.length <= maxChars ? text.split(/\r\n?|\n/, maxLines + 1) : null
    if (!rows || rows.length > maxLines) {
      status.textContent = '源码超过 1,048,576 个字符或 5,000 行，已暂停显示'
      return
    }
    const fragment = document.createDocumentFragment()
    for (const [i, value] of rows.entries()) {
      const row = document.createElement('button')
      row.type = 'button'
      row.dataset.line = i + 1
      const code = document.createElement('code')
      code.textContent = value
      row.append(code)
      fragment.append(row)
    }
    lines.append(fragment)
    if (line) select(lines.children[line - 1])
    lines.scrollTo(left, top)
  }

  function expand(open) {
    panel.classList.toggle('collapsed', !open)
    toggle.setAttribute('aria-expanded', String(open))
  }
  toggle.onclick = () => expand(panel.classList.contains('collapsed'))
  picker.onchange = () => {
    revision++
    render()
  }

  lines.onclick = async event => {
    const row = event.target.closest('button')
    if (!row) return
    const id = ++revision
    const column = clickColumn(event, row.firstElementChild)
    const line = Number(row.dataset.line)
    select(row)
    try {
      const found = await view.jumpToSource({file: active, line, column})
      if (!found && revision === id) status.textContent = '第 ' + line + ' 行未找到预览位置'
    } catch {
      if (revision === id) status.textContent = '预览定位失败'
    }
  }

  function reveal({detail}) {
    if (!sources.has(detail?.file) || !Number.isInteger(detail.line) || detail.line < 1) return
    revision++
    expand(true)
    picker.value = detail.file
    render()
    const row = lines.children[detail.line - 1]
    if (!row) return
    select(row)
    row.scrollIntoView({block:'nearest', inline:'nearest'})
    // A long source line can extend beyond the panel's right edge.
    const code = row.firstElementChild
    if (!code.firstChild || !Number.isInteger(detail.column)) return
    const offset = Array.from(code.textContent).slice(0, Math.max(0, detail.column - 1)).join('').length
    const range = document.createRange()
    range.setStart(code.firstChild, offset)
    range.collapse(true)
    const {x} = range.getBoundingClientRect()
    const bounds = lines.getBoundingClientRect()
    if (x < bounds.left || x > bounds.right) lines.scrollLeft += x - bounds.left - bounds.width / 2
  }
  stage.addEventListener('typst-source', reveal)

  function update(files) {
    revision++
    sources = new Map(files.filter(({file, text}) => /\.typ$/i.test(file) && typeof text === 'string')
      .map(({file, text}) => [file, text]))
    picker.replaceChildren()
    for (const file of sources.keys()) {
      const option = document.createElement('option')
      option.textContent = option.value = file
      picker.append(option)
    }
    if (sources.has(active)) picker.value = active
    panel.hidden = !sources.size
    layout.classList.toggle('with-typst-source', !panel.hidden)
    render()
  }
  function destroy() {
    stage.removeEventListener('typst-source', reveal)
    update([])
    panel.remove()
  }
  return {update, destroy}
}
