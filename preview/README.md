# Typst Office 本地只读预览

解压完整包，使用 Node.js 22 或更高版本，在包含 server.mjs 的目录运行以下命令。打开终端输出的地址，默认是 http://127.0.0.1:4717 。

```sh
node server.mjs
```

可选择内置的六个示例，也可打开自己的 DOCX 或 XLSX。浏览器本地读取文件，无需上传。Word 支持翻页和缩放，Excel 保留工作表切换、选取和复制。演示只面向可信文档，不提供文件写回。端口可用 PORT 环境变量设置。

## 跟随 Typst 代码变化

使用本仓库支持 Office 输出的 Typst CLI。在项目目录运行第一条命令，在预览目录运行第二条，路径指向同一份输出文件。

```sh
typst watch report.typ report.docx
node server.mjs /absolute/path/to/report.docx
```

Excel 项目使用相同方式，将输出改为 report.xlsx。服务仅绑定本机，指定的输出文件可被本机其他进程读取。页面每 600 毫秒检查修改时间与大小，文件变化后重新打开。文件未生成时页面继续等待。编译错误请看 CLI，旧文件仍会显示。Word 只绘制当前页，重开时仍需全量分页。工作簿会话会重建。

## 验收边界

- Word 章节示例页码为 i 和 1。长表已重复表头。当前长表为 4 页、审批单为 2 页，桌面 Word 分别为 6 页、1 页。数学符号有回退字体，公式位置仍需对照。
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
node preview/server.mjs
```

## 依赖与授权

- [OpenDoc 2e481b8](https://github.com/lihongjie0209/opendoc/commit/2e481b83a12e5554832b81dc72e8631bf7c95ced) 和 [OpenCalc 0efa6f6](https://github.com/lihongjie0209/opencalc/commit/0efa6f6198f279a48f9e09a43c6b645d6576c5b5) 来自 CasualOffice，遵循 Apache-2.0。此构建包含分节页码、跨页表头、图表字号和打印名称修复。包版本号沿用上游，复现请以提交号为准。
- 字体含 Noto Sans SC、Noto Sans Math 及引擎自带字体，授权文件位于 site/assets/licenses 及各引擎字体目录。
