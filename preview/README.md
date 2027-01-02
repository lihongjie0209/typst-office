# Typst Office 只读预览

完整包包含 Rust 服务、配套 Typst CLI 和本地浏览器资源。启动后打开终端输出的地址，默认是 http://127.0.0.1:4717 。服务只监听本机，可用 `--port` 或 PORT 更换端口。浏览器运行 PDF.js、OpenDoc 和 OpenCalc，不需要 Node 服务或外部 CDN。

```sh
./typst-office-preview
./typst-office-preview report.typ --format pdf
./typst-office-preview word.typ --format docx
./typst-office-preview orders.typ --format xlsx
./typst-office-preview report.docx
./typst-office-preview report.typ --format pdf --memory
```

Windows 使用同名 .exe。无参数可打开七个示例或本地文件。输入 .typ 时默认 PDF，使用配套 CLI 的 watch 监听主文件和依赖。CLI 查找顺序为 TYPST_BIN、服务同目录、PATH。旧版 CLI 无法提供配对的定位索引，请使用同次构建的 CLI。编译结果与索引保存在临时目录，正常退出时清理。编译错误见终端，页面保留上次成功的结果。直接传入 PDF、DOCX、XLSX 可跟随已有文件，此模式没有源码栏。

仅用于可信文件。服务没有身份验证，同一台机器上的进程可以访问预览、主源码和参与定位的项目源码。不要公开转发端口。网页没有写回功能。

## 进程内编译

三种 .typ 输出都可加 `--memory`，由 Rust 服务复用编译会话，监听主文件和依赖，无需 CLI 或临时产物。包依赖须已在本地缓存。PDF 模式从 Typst 版面按需生成可见页 PNG，访问 /output 才导出 PDF。打开已有 PDF 仍使用 PDF.js。Word 和 Excel 仍在内存中生成完整 Office 文件。

Rust 项目可用仓库内 preview 路径依赖。虚拟文件可用以下方式编译。

```rust
use typst_office_preview::Session;

fn render() -> Result<Vec<u8>, String> {
    let mut session = Session::memory("main.typ")?;
    session.update_source("main.typ", "= Hello")?;
    Ok(session.compile("docx")?.bytes)
}
```

保留 Session 并重复调用 update_source 与 compile 可复用缓存。磁盘项目使用 Session::new，clear_source 可撤销内存覆盖。

## 定位和局部更新

点击源码行可跳至对应页面或单元格，点击正文或选择单元格可反查源码。源码行列、页、工作表和单元格序号从 1 开始。源码列按 Unicode 标量计数。源码最多传输 128 个文件、合计 4 MiB，面板对超过 5000 行或 1 Mi 个 UTF-16 码元的文件暂停显示。

| 输出 | 定位 | 局部更新和退回条件 |
| --- | --- | --- |
| PDF | 字形簇、图片与形状，最多 131072 个字形 | 内存模式按页获取图像，文件模式重新打开 PDF。当前页指纹一致时跳过栅格化，否则离屏绘制当前页，只写入变化的 128 × 128 像素图块 |
| DOCX | 按阅读顺序将最多 20000 个源码片段匹配到前 512 页正文和表格物理行。重复文字、浮动内容或换行可能近似或缺失 | 普通段落增删、列表文字和同结构表格文字修改时，复用未变段落并从安全边界重新分页。仍需导入并比较整个 DOCX。不支持的样式、媒体、结构变化或缺字时完整打开。当前页绘制内容和分辨率未变时跳过栅格化 |
| XLSX | 最多 4096 个显式单元格，支持合并、excel.at。动态展开与原生表格可能缺失 | 同类型数字、文本和支持的已有普通公式原位更新，自动重算依赖它们的普通 A1 公式，包括范围和跨表引用。单独调整显式行高列宽或兼容的纯色填充可局部刷新。混合数据和布局更新、不支持的公式、样式或结构变化，共享或数组公式、手动计算、复杂部件、超过 8 MiB 的包或超过 256 处更新时重新打开 |

WebSocket /events 推送版本和错误通知，浏览器按需请求 /revision。断线时每 250 毫秒检查版本并尝试重连。服务只保留当前快照和上一个版本到当前版本的工作簿差分。错过版本、校验失败或无法原位更新时重新取完整文件。页面的图块统计仅表示写到可见画布的范围。

## 连续滚动和重算

PDF 和 Word 默认单页显示。点击工具栏的「连续滚动」可切换到多页视图，翻页、源码跳转和缩放仍可用。刷新时保持当前页和页内偏移。浏览器为每页存储尺寸，最多挂载 9 张画布，同时最多请求 2 页。PDF 混合尺寸页面进入视口后校正高度。极小页面在单屏超过 9 页时只加载焦点附近的页面。此限制针对画布，文档解析和排版仍会占用内存。

用 word.typ 滚动到第 32 页，修改最后一段并保存，状态栏会显示复用页数。用 orders.typ 将苹果数量从 25 改成 32，Orders 的合计与 Summary 的跨表引用会同步变化。状态栏的单元格数仅统计直接更新的输入。公式缓存不会作为用户输入写入，遇到不支持的改动时会重开工作簿。

## 独立浏览器 SDK

执行 `bash preview/package.sh /absolute/output` 生成 npm 压缩包。安装后把包内 site 整个目录按原结构托管在同源静态路径。容器需要明确高度。以下代码使用浏览器模块，适用于自有页面。

```js
import {createPreview} from '/viewer/index.js'
const stage = document.querySelector('main')
const view = createPreview(stage)
stage.addEventListener('typst-source', e => console.log(e.detail))
await view.open('report.pdf', await (await fetch('/report.pdf')).arrayBuffer())
await view.setContinuous(true)
await view.setZoom(1.25)
await view.refresh(await (await fetch('/report.pdf')).arrayBuffer())
view.destroy()
```

可向 open 或 refresh 额外传入配套服务 /revision 响应中的 map，再调用 jumpToSource。可用 occurrence 指定同一源码的第几次出现，从 1 开始。每次提交触发 typst-render，事件 detail 包含当前页、continuous、reusedPages 和更新统计，后台页面加载错误触发 typst-error。被新请求取代的加载返回 null。Excel 的 patch 仅接受由同版本比较得出的安全更新，返回 false 时需 refresh。接口详见 site/index.d.ts。

## 验收边界

- Word 章节示例页码为 i 和 1。长表已重复表头。当前长表为 6 页、审批单为 1 页，与桌面 Word 总页数相同。浏览器长表每页行数仍有差异。数学符号有回退字体，公式位置仍需对照。
- Excel 预览可能重算公式。图表字号已修正。纵轴标题、雷达图和部分图表样式仍有限制。正式打印和关键数值请在 Office 中复核。
- 仅演示浏览和跟随文件，未提供外部 Office 文件的差分重排或源码定位。

## 从源码构建

在 typst-office 仓库根目录使用 Linux x86_64、Rust 1.96、Node 22+、Git、curl 和 Bash。构建脚本会校验两个仓库的提交与下载文件的 SHA-256。构建和示例目录应为专用目录。

```sh
rustup toolchain install 1.96.0 --profile minimal --target wasm32-unknown-unknown
cargo +1.96.0 build --locked -p typst-cli
e=$(mktemp -d)
bash preview/build.sh "$e"
bash preview/fixtures.sh target/debug/typst "$e/examples"
bash preview/assemble.sh "$e" "$e/examples"
CJK_FONT="$e/cjk.ttf" MATH_FONT="$e/math.ttf" PREVIEW_STRICT=1 \
  node tests/preview/run.mjs "$e/examples" "$e/opendoc/packages/opendoc-viewer" "$e/opencalc/sdk/packages/sheet"
cargo +1.96.0 run --locked --manifest-path preview/Cargo.toml -- --site preview/site
```

## 依赖与授权

- [Mozilla PDF.js](https://github.com/mozilla/pdf.js) 使用 pdfjs-dist 6.5.438，遵循 Apache-2.0。脚本、Worker、字符映射、标准字体和图像解码器随包提供，查看 PDF 不需要连接 CDN。

- [OpenDoc 60849af](https://github.com/lihongjie0209/opendoc/commit/60849afc874448ee7fea8fedfd4e5e714e9ef5c9) 和 [OpenCalc 0efa6f6](https://github.com/lihongjie0209/opencalc/commit/0efa6f6198f279a48f9e09a43c6b645d6576c5b5) 来自 CasualOffice，遵循 Apache-2.0。此构建包含分节页码、跨页表头、图表字号和打印名称修复。包版本号沿用上游，复现请以提交号为准。
- 字体含 Noto Sans SC、Noto Sans Math 及引擎自带字体，授权文件位于 site/assets/licenses 及各引擎字体目录。
