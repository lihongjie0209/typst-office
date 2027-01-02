# Typst Office 本地只读预览

解压完整包，使用 Node.js 22 或更高版本，在包含 server.mjs 的目录运行以下命令。打开终端输出的地址，默认是 http://127.0.0.1:4717 。

```sh
node server.mjs
```

可选择内置的七个示例，也可打开自己的 PDF、DOCX 或 XLSX。浏览器本地读取文件，无需上传。PDF 和 Word 支持翻页和缩放，Excel 保留工作表切换、选取和复制。演示只面向可信文档，不提供文件写回。端口可用 PORT 环境变量设置。

## PDF 实时预览

安装 Typst CLI 并将其加入 PATH，或用环境变量 TYPST_BIN 指定可执行文件。传入可信的 Typst 主文件即可启动监听。服务会在独立临时目录生成 PDF，不覆盖源文件旁的同名 PDF。退出服务时会清理临时目录。

```sh
node server.mjs /absolute/path/to/report.typ
```

如果已有编译流程，也可以使用 `node server.mjs /absolute/path/to/report.pdf` 跟随现有文件，此模式无需安装 Typst。浏览器每 250 毫秒检查 PDF 的修改时间和大小，发生变化后重新解析并绘制当前页。若当前页不再存在会回到最后一页。编译失败时保留最后一次成功的画面，诊断信息在终端显示。打印时请使用原始 PDF。

预览使用本地 PDF.js 解析输出文件，支持翻页和缩放。当前没有源码定位、编辑、表单填写或带密码的 PDF 解锁功能。

## Word 与 Excel 实时预览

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

- [Mozilla PDF.js](https://github.com/mozilla/pdf.js) 使用 pdfjs-dist 6.5.438，遵循 Apache-2.0。脚本、Worker、字符映射、标准字体和图像解码器随包提供，查看 PDF 不需要连接 CDN。

- [OpenDoc 2e481b8](https://github.com/lihongjie0209/opendoc/commit/2e481b83a12e5554832b81dc72e8631bf7c95ced) 和 [OpenCalc 0efa6f6](https://github.com/lihongjie0209/opencalc/commit/0efa6f6198f279a48f9e09a43c6b645d6576c5b5) 来自 CasualOffice，遵循 Apache-2.0。此构建包含分节页码、跨页表头、图表字号和打印名称修复。包版本号沿用上游，复现请以提交号为准。
- 字体含 Noto Sans SC、Noto Sans Math 及引擎自带字体，授权文件位于 site/assets/licenses 及各引擎字体目录。
