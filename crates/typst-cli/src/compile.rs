use std::ffi::OsStr;
use std::path::Path;

use chrono::{DateTime, Datelike, Timelike, Utc};
use ecow::eco_format;
use parking_lot::RwLock;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use typst::diag::{
    At, HintedStrResult, HintedString, SourceDiagnostic, SourceResult, StrResult, Warned,
    bail,
};
use typst::foundations::{Datetime, Smart};
use typst::layout::{PageRange, PageRanges};
use typst::model::Document;
use typst::syntax::Span;
use typst_bundle::{Bundle, BundleOptions, VirtualFs};
use typst_html::{HtmlDocument, HtmlFormatOptions, HtmlOptions};
use typst_kit::diagnostics::DiagnosticWorld;
use typst_kit::timer::Timer;
use typst_layout::{Page, PagedDocument};
use typst_pdf::{PdfFormatOptions, PdfOptions, PdfStandards, Timestamp};
use typst_render::{PngFormat, PngFormatOptions, RenderOptions};
use typst_svg::{SvgFormat, SvgFormatOptions, SvgOptions};
use typst_utils::Scalar;

use crate::args::{
    self, CompileArgs, CompileCommand, DepsFormat, DiagnosticFormat, Input, Output,
    OutputFormat, WatchCommand,
};
use crate::deps::write_deps;
use crate::watch::Status;
use crate::world::SystemWorld;
use crate::{set_failed, terminal};

#[cfg(feature = "http-server")]
use typst_kit::server::HttpServer;

/// Execute a compilation command.
pub fn compile(command: &'static CompileCommand) -> HintedStrResult<()> {
    let mut timer = Timer::new_or_placeholder(command.args.timings.clone());
    let mut config = CompileConfig::new(command)?;
    let mut world = SystemWorld::new(
        Some(&command.args.input),
        &command.args.world,
        &command.args.process,
    )
    .map_err(|err| eco_format!("{err}"))?;
    timer.record(&mut world, |world| compile_once(world, &mut config))?
}

/// A preprocessed `CompileCommand`.
pub struct CompileConfig {
    /// Static warnings to emit after compilation.
    pub warnings: Vec<HintedString>,
    /// Whether we are watching.
    pub watching: bool,
    /// Whether to clear the terminal on recompilation (only while watching).
    pub fullscreen: bool,
    /// Path to input Typst file or stdin.
    pub input: Input,
    /// Path to output file (PDF, PNG, SVG, HTML, DOCX, or XLSX).
    pub output: Output,
    /// The format of the output file.
    pub output_format: OutputFormat,
    /// Reject Office files with compilation warnings.
    pub office_strict: bool,
    /// Optional source of Word styles.
    pub docx_template: Option<std::path::PathBuf>,
    /// Whether to make the serialized document pretty.
    pub pretty: Option<bool>,
    /// Which pages to export.
    pub pages: Option<PageRanges>,
    /// The document's creation date formatted as a UNIX timestamp, with UTC suffix.
    pub creation_timestamp: Option<DateTime<Utc>>,
    /// The format to emit diagnostics in.
    pub diagnostic_format: DiagnosticFormat,
    /// Opens the output file with the default viewer or a specific program after
    /// compilation.
    pub open: Option<Option<String>>,
    /// A list of standards the PDF should conform to.
    pub pdf_standards: Option<PdfStandards>,
    /// Whether to write PDF (accessibility) tags.
    pub tagged: Option<bool>,
    /// A destination to write a list of dependencies to.
    pub deps: Option<Output>,
    /// The format to use for dependencies.
    pub deps_format: DepsFormat,
    /// The PPI (pixels per inch) to use for PNG export.
    pub ppi: Option<f64>,
    /// The export cache for images, used for caching output files in `typst
    /// watch` sessions with images.
    pub export_cache: ExportCache,
    /// Server for `typst watch` to HTML.
    #[cfg(feature = "http-server")]
    pub server: Option<HttpServer>,
}

impl CompileConfig {
    /// Preprocess a `CompileCommand`, producing a compilation config.
    pub fn new(command: &CompileCommand) -> HintedStrResult<Self> {
        Self::new_impl(&command.args, None)
    }

    /// Preprocess a `WatchCommand`, producing a compilation config.
    pub fn watching(command: &WatchCommand) -> HintedStrResult<Self> {
        Self::new_impl(&command.args, Some(command))
    }

    /// The shared implementation of [`CompileConfig::new`] and
    /// [`CompileConfig::watching`].
    fn new_impl(
        args: &CompileArgs,
        watch: Option<&WatchCommand>,
    ) -> HintedStrResult<Self> {
        let mut warnings = Vec::new();
        let input = args.input.clone();

        let output_format = if let Some(specified) = args.format {
            specified
        } else if let Some(Output::Path(output)) = &args.output {
            match output.extension() {
                Some(ext) if ext.eq_ignore_ascii_case("pdf") => OutputFormat::Pdf,
                Some(ext) if ext.eq_ignore_ascii_case("png") => OutputFormat::Png,
                Some(ext) if ext.eq_ignore_ascii_case("svg") => OutputFormat::Svg,
                Some(ext) if ext.eq_ignore_ascii_case("html") => OutputFormat::Html,
                Some(ext) if ext.eq_ignore_ascii_case("docx") => OutputFormat::Docx,
                Some(ext) if ext.eq_ignore_ascii_case("xlsx") => OutputFormat::Xlsx,
                _ => bail!(
                    "could not infer output format for path {}.\n\
                     consider providing the format manually with `--format/-f`",
                    output.display(),
                ),
            }
        } else {
            OutputFormat::Pdf
        };

        let output = args.output.clone().unwrap_or_else(|| {
            let Input::Path(path) = &input else {
                panic!("output must be specified when input is from stdin, as guarded by the CLI");
            };
            Output::Path(path.with_extension(
                match output_format {
                    OutputFormat::Pdf => "pdf",
                    OutputFormat::Png => "png",
                    OutputFormat::Svg => "svg",
                    OutputFormat::Html => "html",
                    OutputFormat::Docx => "docx",
                    OutputFormat::Xlsx => "xlsx",
                    OutputFormat::Bundle => "",
                },
            ))
        });

        if matches!(output_format, OutputFormat::Docx | OutputFormat::Xlsx) {
            if let (Input::Path(source), Output::Path(dest)) = (&input, &output)
                && (source == dest
                    || source
                        .canonicalize()
                        .is_ok_and(|p| dest.canonicalize().ok() == Some(p)))
            {
                bail!("cannot overwrite the input file with an Office document");
            }
        } else if args.office_strict {
            bail!("--office-strict requires DOCX or XLSX output");
        }

        if args.pages.is_some() {
            match output_format {
                OutputFormat::Docx => bail!("cannot use `--pages` with DOCX export"),
                OutputFormat::Xlsx => bail!("cannot use `--pages` with XLSX export"),
                _ => {}
            }
        }

        let pages = args.pages.as_ref().map(|export_ranges| {
            PageRanges::new(
                export_ranges
                    .iter()
                    .map(|r| PageRange::new(*r.0.start(), *r.0.end()))
                    .collect(),
            )
        });

        if args.no_pdf_tags {
            warnings.push(
                "`--no-pdf-tags` is deprecated, use `--pdf-tagged=false` instead".into(),
            );
        }

        let tagged = if let Some(tagged) = args.pdf_tagged {
            if tagged && pages.is_some() {
                bail!("cannot enable PDF tags when exporting a page range");
            }
            Some(tagged)
        } else {
            if output_format == OutputFormat::Pdf && pages.is_some() && !args.no_pdf_tags
            {
                warnings.push(
                    HintedString::from("using `--pages` implies `--pdf-tagged=false`")
                        .with_hints([
                            "the resulting PDF will be inaccessible".into(),
                            "add `--pdf-tagged=false` to silence this warning".into(),
                        ]),
                );
            }

            (args.no_pdf_tags || pages.is_some()).then_some(false)
        };

        if tagged == Some(false) {
            const ACCESSIBLE: &[(args::PdfStandard, &str)] = &[
                (args::PdfStandard::A_1a, "PDF/A-1a"),
                (args::PdfStandard::A_2a, "PDF/A-2a"),
                (args::PdfStandard::A_3a, "PDF/A-3a"),
                (args::PdfStandard::UA_1, "PDF/UA-1"),
            ];

            for (standard, name) in ACCESSIBLE {
                if args.pdf_standard.contains(standard) {
                    if args.no_pdf_tags {
                        bail!("cannot disable PDF tags when exporting a {name} document");
                    } else {
                        let mut err = HintedString::from(eco_format!(
                            "cannot disable PDF tags when exporting a {name} document",
                        ));
                        if args.pages.is_some() {
                            err.hint("using --pages implies --pdf-tagged=false");
                        }
                        return Err(err);
                    }
                }
            }
        }

        let pdf_standards = (!args.pdf_standard.is_empty())
            .then(|| PdfStandards::new(args.pdf_standard.iter().copied()))
            .transpose()?;

        #[cfg(feature = "http-server")]
        let server = if let Some(command) = watch
            && !command.server.no_serve
            && matches!(output_format, OutputFormat::Html | OutputFormat::Bundle)
        {
            Some(HttpServer::new(
                &eco_format!("{input}"),
                command.server.port,
                !command.server.no_reload,
            )?)
        } else {
            None
        };

        let fullscreen = watch.map(|command| !command.no_fullscreen).unwrap_or(true);

        let mut deps = args.deps.clone();
        let mut deps_format = args.deps_format;

        if let Some(path) = &args.make_deps
            && deps.is_none()
        {
            deps = Some(Output::Path(path.clone()));
            deps_format = DepsFormat::Make;
            warnings.push(
                "--make-deps is deprecated, use --deps and --deps-format instead".into(),
            );
        }

        if let Some(template) = &args.docx_template {
            if !matches!(output_format, OutputFormat::Docx) {
                bail!("--docx-template requires DOCX output");
            }
            for target in std::iter::once(&output).chain(&deps) {
                if let Output::Path(path) = target
                    && (path == template
                        || template
                            .canonicalize()
                            .is_ok_and(|p| path.canonicalize().ok() == Some(p)))
                {
                    bail!("cannot overwrite the DOCX template");
                }
            }
        }

        match (&output, &deps, watch) {
            (Output::Stdout, _, Some(_)) => {
                bail!("cannot write document to stdout in watch mode");
            }
            (_, Some(Output::Stdout), Some(_)) => {
                bail!("cannot write dependencies to stdout in watch mode")
            }
            (Output::Stdout, Some(Output::Stdout), _) => {
                bail!("cannot write both output and dependencies to stdout")
            }
            _ => {}
        }

        Ok(Self {
            warnings,
            watching: watch.is_some(),
            input,
            output,
            output_format,
            office_strict: args.office_strict,
            docx_template: args.docx_template.clone(),
            pretty: args.pretty,
            pages,
            pdf_standards,
            tagged,
            creation_timestamp: args
                .world
                .creation_timestamp
                .map(|time| {
                    chrono::DateTime::from_timestamp(time, 0)
                        .ok_or("creation timestamp is out of range")
                })
                .transpose()?,
            ppi: args.ppi,
            diagnostic_format: args.process.diagnostic_format,
            open: args.open.clone(),
            export_cache: ExportCache::new(),
            deps,
            deps_format,
            #[cfg(feature = "http-server")]
            server,
            fullscreen,
        })
    }
}

/// Compile a single time.
///
/// Returns whether it compiled without errors.
#[typst_macros::time(name = "compile once")]
pub fn compile_once(
    world: &mut SystemWorld,
    config: &mut CompileConfig,
) -> HintedStrResult<()> {
    let start = std::time::Instant::now();
    if config.watching {
        Status::Compiling.print(config).unwrap();
    }

    world.docx_template =
        config.docx_template.as_ref().map(|path| world.workdir().join(path));
    let Warned { output, mut warnings } = compile_and_export(world, config);

    // Add static warnings (for deprecated CLI flags and such).
    for warning in &config.warnings {
        warnings.push(warning.clone().into_warning_at(Span::detached()));
    }

    match &output {
        // Print success message and possibly warnings.
        Ok(_) => {
            let duration = start.elapsed();
            if config.watching {
                if warnings.is_empty() {
                    Status::Success(duration).print(config).unwrap();
                } else {
                    Status::PartialSuccess(duration).print(config).unwrap();
                }
            }

            print_diagnostics(world, &[], &warnings, config.diagnostic_format)
                .map_err(|err| eco_format!("failed to print diagnostics ({err})"))?;

            open_output(config)?;
        }

        // Print failure message and diagnostics.
        Err(errors) => {
            set_failed();

            if config.watching {
                Status::Error.print(config).unwrap();
            }

            print_diagnostics(world, errors, &warnings, config.diagnostic_format)
                .map_err(|err| eco_format!("failed to print diagnostics ({err})"))?;
        }
    }

    if let Some(dest) = &config.deps {
        if matches!(config.output_format, OutputFormat::Docx | OutputFormat::Xlsx)
            && overwrites_dependency(world, dest)
        {
            bail!("cannot overwrite an Office input with a dependency list");
        }
        write_deps(world, dest, config.deps_format, output.as_deref().ok())
            .map_err(|err| eco_format!("failed to create dependency file ({err})"))?;
    }

    Ok(())
}

/// Compile and then export the document.
fn compile_and_export(
    world: &mut SystemWorld,
    config: &mut CompileConfig,
) -> Warned<SourceResult<Vec<Output>>> {
    match config.output_format {
        OutputFormat::Pdf | OutputFormat::Png | OutputFormat::Svg => typst::compile::<
            PagedDocument,
        >(world)
        .and_then(|document| {
            export_paged(&document, config).and_then(|outputs| {
                if matches!(config.output_format, OutputFormat::Pdf) {
                    publish_map(world, config, || {
                        let pages = document
                            .pages()
                            .iter()
                            .map(|page| format!("{:032x}", typst_utils::hash128(page)))
                            .collect();
                        (crate::preview_pdf::locations(world, &document), pages)
                    })
                    .at(Span::detached())?;
                }
                Ok(outputs)
            })
        }),
        OutputFormat::Html => {
            let Warned { output, warnings } = typst::compile::<HtmlDocument>(world);
            let result = output.and_then(|document| export_html(&document, config));
            Warned {
                output: result.map(|()| vec![config.output.clone()]),
                warnings,
            }
        }
        OutputFormat::Docx => export_office(
            config,
            "DOCX",
            typst::compile(world),
            |world, doc| {
                if overwrites_dependency(world, &config.output) {
                    bail!(
                        Span::detached(),
                        "cannot overwrite an input with a DOCX document"
                    );
                }
                let Some(path) = &config.docx_template else {
                    return typst_docx::docx(doc);
                };
                let bytes = read_docx_template(path)
                    .map_err(|err| {
                        eco_format!(
                            "failed to read DOCX template {} ({err})",
                            path.display()
                        )
                    })
                    .at(Span::detached())?;
                typst_docx::docx_with_template(doc, &bytes)
            },
            crate::preview_doc::locations,
            world,
        ),
        OutputFormat::Xlsx => export_office(
            config,
            "XLSX",
            typst::compile(world),
            |_, doc| typst_xlsx::xlsx(doc),
            crate::preview_sheet::locations,
            world,
        ),
        OutputFormat::Bundle => typst::compile::<Bundle>(world)
            .and_then(|bundle| export_bundle(bundle, config)),
    }
}

/// Compile and validate the whole package before replacing an existing file.
fn export_office<T>(
    config: &CompileConfig,
    format: &str,
    mut result: Warned<SourceResult<T>>,
    encode: impl FnOnce(&mut SystemWorld, &T) -> SourceResult<Vec<u8>>,
    locations: impl FnOnce(&dyn typst::World, &T) -> serde_json::Value,
    world: &mut SystemWorld,
) -> Warned<SourceResult<Vec<Output>>> {
    if config.office_strict && result.output.is_ok() && !result.warnings.is_empty() {
        for warning in result.warnings.make_mut() {
            warning.severity = typst::diag::Severity::Error;
        }
        return Err(result.warnings).into();
    }
    result.and_then(|doc| {
        let buffer = encode(world, &doc)?;
        write_office(&config.output, &buffer)
            .map_err(|err| eco_format!("failed to write {format} file ({err})"))
            .at(Span::detached())?;
        publish_map(world, config, || (locations(world, &doc), vec![]))
            .at(Span::detached())?;
        Ok(vec![config.output.clone()])
    })
}

/// A source-level template is tracked by Typst's file loader. Check after
/// compilation so a relative path cannot silently replace the template.
fn overwrites_dependency(world: &mut SystemWorld, output: &Output) -> bool {
    let Output::Path(path) = output else { return false };
    let Ok(canonical) = path.canonicalize() else { return false };
    world
        .dependencies()
        .any(|dep| dep == canonical || dep.canonicalize().is_ok_and(|p| p == canonical))
}

fn read_docx_template(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    const LIMIT: u64 = 64 * 1024 * 1024;
    if !path.metadata()?.is_file() {
        return Err(Error::new(ErrorKind::InvalidInput, "expected a regular file"));
    }
    let file = std::fs::File::open(path)?;
    let mut buffer = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut buffer)?;
    if buffer.len() as u64 > LIMIT {
        return Err(Error::new(ErrorKind::InvalidData, "template exceeds 64 MiB"));
    }
    Ok(buffer)
}

fn write_office(output: &Output, buffer: &[u8]) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};

    let Output::Path(path) = output else {
        return output.write(buffer);
    };
    // Use a sibling temporary file so persist can rename on the same filesystem.
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "expected a writable regular file",
            ));
        }
        Ok(meta) => file.as_file().set_permissions(meta.permissions())?,
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    file.write_all(buffer)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// Export to HTML.
fn export_html(document: &HtmlDocument, config: &CompileConfig) -> SourceResult<()> {
    let options = html_options(config);
    let html = typst_html::html(document, &options)?;
    let result = config.output.write(html.as_bytes());

    #[cfg(feature = "http-server")]
    if let Some(server) = &config.server {
        server.set_html(html);
    }

    result
        .map_err(|err| eco_format!("failed to write HTML file ({err})"))
        .at(Span::detached())
}

/// Export to a paged target format.
fn export_paged(
    document: &PagedDocument,
    config: &CompileConfig,
) -> Warned<SourceResult<Vec<Output>>> {
    match config.output_format {
        OutputFormat::Pdf => {
            export_pdf(document, config).and_then(|()| Ok(vec![config.output.clone()]))
        }
        OutputFormat::Png => export_image(document, config, ImageExportFormat::Png)
            .at(Span::detached())
            .into(),
        OutputFormat::Svg => export_image(document, config, ImageExportFormat::Svg)
            .at(Span::detached())
            .into(),
        OutputFormat::Html
        | OutputFormat::Docx
        | OutputFormat::Xlsx
        | OutputFormat::Bundle => unreachable!(),
    }
}

/// Export to a PDF.
fn export_pdf(
    document: &PagedDocument,
    config: &CompileConfig,
) -> Warned<SourceResult<()>> {
    let options = pdf_options(config);
    typst_pdf::pdf(document, &options).and_then(|buffer| {
        config
            .output
            .write(&buffer)
            .map_err(|err| eco_format!("failed to write PDF file ({err})"))
            .at(Span::detached())?;
        Ok(())
    })
}

/// Export to a bundle, a collection of files in a directory.
fn export_bundle(
    bundle: Bundle,
    config: &CompileConfig,
) -> Warned<SourceResult<Vec<Output>>> {
    let options = BundleOptions {
        html: html_options(config),
        pdf: pdf_options(config),
        png: png_options(config),
        svg: svg_options(config),
    };

    typst_bundle::export(&bundle, &options).and_then(|fs| {
        let root = match &config.output {
            Output::Path(path) => path,
            Output::Stdout => {
                bail!(Span::detached(), "cannot write bundle to standard output")
            }
        };

        let outputs = write_virtual_fs(root, &fs).at(Span::detached())?;

        #[cfg(feature = "http-server")]
        if let Some(server) = &config.server {
            server.set_bundle(bundle, fs);
        }

        Ok(outputs)
    })
}

/// Writes a bundle's files to disk.
fn write_virtual_fs(root: &Path, fs: &VirtualFs) -> StrResult<Vec<Output>> {
    std::fs::create_dir_all(root)
        .map_err(|err| eco_format!("failed to create output directory ({err})"))?;

    fs.par_iter()
        .map(|(path, data)| {
            let realized = path
                .realize(root)
                .map_err(|err| eco_format!("failed to realize path ({err})"))?;

            if let Some(parent) = realized.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|err| eco_format!("failed to create directory ({err})"))?;
            }

            std::fs::write(&realized, data)
                .map_err(|err| eco_format!("failed to write file ({err})"))?;
            Ok(Output::Path(realized))
        })
        .collect()
}

/// Convert [`chrono::DateTime`] to [`Datetime`]
fn convert_datetime<Tz: chrono::TimeZone>(
    date_time: chrono::DateTime<Tz>,
) -> Option<Datetime> {
    Datetime::from_ymd_hms(
        date_time.year(),
        date_time.month().try_into().ok()?,
        date_time.day().try_into().ok()?,
        date_time.hour().try_into().ok()?,
        date_time.minute().try_into().ok()?,
        date_time.second().try_into().ok()?,
    )
}

/// An image format to export in.
#[derive(Copy, Clone)]
enum ImageExportFormat {
    Png,
    Svg,
}

/// Export to one or multiple images.
fn export_image(
    document: &PagedDocument,
    config: &CompileConfig,
    fmt: ImageExportFormat,
) -> StrResult<Vec<Output>> {
    match fmt {
        ImageExportFormat::Png => {
            let options =
                png_options(config).resolve(document.options().get::<PngFormat>());
            export_image_pages(config, document, |page, output| {
                let pixmap = typst_render::render(page, &options);
                let buf = pixmap
                    .encode_png()
                    .map_err(|err| eco_format!("failed to encode PNG file ({err})"))?;
                output
                    .write(&buf)
                    .map_err(|err| eco_format!("failed to write PNG file ({err})"))?;
                Ok(())
            })
        }
        ImageExportFormat::Svg => {
            let options =
                svg_options(config).resolve(document.options().get::<SvgFormat>());
            export_image_pages(config, document, |page, output| {
                let svg = typst_svg::svg(page, &options);
                output
                    .write(svg.as_bytes())
                    .map_err(|err| eco_format!("failed to write SVG file ({err})"))?;
                Ok(())
            })
        }
    }
}

/// Exports the document's pages as separate images, each exported with a
/// format-specific `export_image_page` function.
fn export_image_pages<F>(
    config: &CompileConfig,
    document: &PagedDocument,
    export_image_page: F,
) -> StrResult<Vec<Output>>
where
    F: Fn(&Page, &Output) -> StrResult<()>,
    F: Send + Sync,
{
    // Determine whether we have indexable templates in output
    let can_handle_multiple = match config.output {
        Output::Stdout => false,
        Output::Path(ref output) => {
            output_template::has_indexable_template(output.to_str().unwrap_or_default())
        }
    };

    let exported_pages = document
        .pages()
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            config.pages.as_ref().is_none_or(|exported_page_ranges| {
                exported_page_ranges.includes_page_index(*i)
            })
        })
        .collect::<Vec<_>>();

    if !can_handle_multiple && exported_pages.len() > 1 {
        let err = match config.output {
            Output::Stdout => "to stdout",
            Output::Path(_) => {
                "without a page number template ({p}, {0p}) in the output path"
            }
        };
        bail!("cannot export multiple images {err}");
    }

    // The results are collected in a `Vec<()>` which does not allocate.
    exported_pages
        .par_iter()
        .map(|(i, page)| {
            // Use output with converted path.
            let output = match &config.output {
                Output::Path(path) => {
                    let storage;
                    let path = if can_handle_multiple {
                        storage = output_template::format(
                            path.to_str().unwrap_or_default(),
                            i + 1,
                            document.pages().len(),
                        );
                        Path::new(&storage)
                    } else {
                        path
                    };

                    // If we are not watching, don't use the cache.
                    // If the frame is in the cache, skip it.
                    // If the file does not exist, always create it.
                    if config.watching
                        && config.export_cache.is_cached(*i, page)
                        && path.exists()
                    {
                        return Ok(Output::Path(path.to_owned()));
                    }

                    Output::Path(path.to_owned())
                }
                Output::Stdout => Output::Stdout,
            };

            export_image_page(page, &output)?;

            Ok(output)
        })
        .collect::<StrResult<Vec<Output>>>()
}

mod output_template {
    const INDEXABLE: [&str; 3] = ["{p}", "{0p}", "{n}"];

    pub fn has_indexable_template(output: &str) -> bool {
        INDEXABLE.iter().any(|template| output.contains(template))
    }

    pub fn format(output: &str, this_page: usize, total_pages: usize) -> String {
        // Find the base 10 width of number `i`
        fn width(i: usize) -> usize {
            1 + i.checked_ilog10().unwrap_or(0) as usize
        }

        let other_templates = ["{t}"];
        INDEXABLE.iter().chain(other_templates.iter()).fold(
            output.to_string(),
            |out, template| {
                let replacement = match *template {
                    "{p}" => format!("{this_page}"),
                    "{0p}" | "{n}" => format!("{:01$}", this_page, width(total_pages)),
                    "{t}" => format!("{total_pages}"),
                    _ => unreachable!("unhandled template placeholder {template}"),
                };
                out.replace(template, replacement.as_str())
            },
        )
    }
}

/// Creates options for HTML export.
fn html_options(config: &CompileConfig) -> HtmlOptions {
    HtmlOptions {
        format: HtmlFormatOptions { pretty: config.pretty },
    }
}

/// Creates options for PDF export.
fn pdf_options(config: &CompileConfig) -> PdfOptions {
    // If the timestamp is provided through the CLI, use UTC suffix,
    // else, use the current local time and timezone.
    let timestamp = match config.creation_timestamp {
        Some(timestamp) => convert_datetime(timestamp).map(Timestamp::new_utc),
        None => {
            let local_datetime = chrono::Local::now();
            convert_datetime(local_datetime).and_then(|datetime| {
                Timestamp::new_local(
                    datetime,
                    local_datetime.offset().local_minus_utc() / 60,
                )
            })
        }
    };

    PdfOptions {
        ident: Smart::Auto,
        creator: Smart::Auto,
        timestamp,
        format: PdfFormatOptions {
            pages: config.pages.clone().map(Some),
            standard: config.pdf_standards.clone(),
            tagged: config.tagged.map(Smart::Custom),
            pretty: config.pretty,
        },
    }
}

/// Creates options for SVG export.
fn svg_options(config: &CompileConfig) -> SvgOptions {
    SvgOptions {
        render_bleed: false,
        format: SvgFormatOptions { pretty: config.pretty },
    }
}

/// Creates options for PNG export.
fn png_options(config: &CompileConfig) -> RenderOptions {
    RenderOptions {
        render_bleed: false,
        format: PngFormatOptions { ppi: config.ppi.map(Scalar::new) },
    }
}

/// Caches exported files so that we can avoid re-exporting them if they haven't
/// changed.
///
/// This is done by having a list of size `files.len()` that contains the hashes
/// of the last rendered frame in each file. If a new frame is inserted, this
/// will invalidate the rest of the cache, this is deliberate as to decrease the
/// complexity and memory usage of such a cache.
pub struct ExportCache {
    /// The hashes of last compilation's frames.
    pub cache: RwLock<Vec<u128>>,
}

impl ExportCache {
    /// Creates a new export cache.
    pub fn new() -> Self {
        Self { cache: RwLock::new(Vec::with_capacity(32)) }
    }

    /// Returns true if the entry is cached and appends the new hash to the
    /// cache (for the next compilation).
    pub fn is_cached(&self, i: usize, page: &Page) -> bool {
        let hash = typst::utils::hash128(page);

        let mut cache = self.cache.upgradable_read();
        if i >= cache.len() {
            cache.with_upgraded(|cache| cache.push(hash));
            return false;
        }

        cache.with_upgraded(|cache| std::mem::replace(&mut cache[i], hash) == hash)
    }
}

/// Opens the output if desired.
fn open_output(config: &mut CompileConfig) -> StrResult<()> {
    let Some(viewer) = config.open.take() else { return Ok(()) };

    #[cfg(feature = "http-server")]
    if let Some(server) = &config.server {
        let url = format!("http://{}", server.addr());
        return open_path(OsStr::new(&url), viewer.as_deref());
    }

    // Can't open stdout.
    let Output::Path(path) = &config.output else { return Ok(()) };

    // Some resource openers require the path to be canonicalized.
    let path = path
        .canonicalize()
        .map_err(|err| eco_format!("failed to canonicalize path ({err})"))?;

    open_path(path.as_os_str(), viewer.as_deref())
}

/// Opens the given file using:
///
/// - The default file viewer if `app` is `None`.
/// - The given viewer provided by `app` if it is `Some`.
fn open_path(path: &OsStr, viewer: Option<&str>) -> StrResult<()> {
    if let Some(viewer) = viewer {
        open::with_detached(path, viewer)
            .map_err(|err| eco_format!("failed to open file with {viewer} ({err})"))
    } else {
        open::that_detached(path).map_err(|err| {
            let openers = open::commands(path)
                .iter()
                .map(|command| command.get_program().to_string_lossy())
                .collect::<Vec<_>>()
                .join(", ");
            eco_format!(
                "failed to open file with any of these resource openers: {openers} \
                 ({err})",
            )
        })
    }
}

/// Print diagnostic messages to the terminal.
pub fn print_diagnostics(
    world: &dyn DiagnosticWorld,
    errors: &[SourceDiagnostic],
    warnings: &[SourceDiagnostic],
    format: DiagnosticFormat,
) -> Result<(), codespan_reporting::files::Error> {
    typst_kit::diagnostics::emit(
        &mut terminal::out(),
        world,
        errors.iter().chain(warnings),
        match format {
            DiagnosticFormat::Human => typst_kit::diagnostics::DiagnosticFormat::Human,
            DiagnosticFormat::Short => typst_kit::diagnostics::DiagnosticFormat::Short,
        },
    )
}

impl From<args::PdfStandard> for typst_pdf::PdfStandard {
    fn from(standard: args::PdfStandard) -> Self {
        match standard {
            args::PdfStandard::V_1_4 => typst_pdf::PdfStandard::V_1_4,
            args::PdfStandard::V_1_5 => typst_pdf::PdfStandard::V_1_5,
            args::PdfStandard::V_1_6 => typst_pdf::PdfStandard::V_1_6,
            args::PdfStandard::V_1_7 => typst_pdf::PdfStandard::V_1_7,
            args::PdfStandard::V_2_0 => typst_pdf::PdfStandard::V_2_0,
            args::PdfStandard::A_1b => typst_pdf::PdfStandard::A_1b,
            args::PdfStandard::A_1a => typst_pdf::PdfStandard::A_1a,
            args::PdfStandard::A_2b => typst_pdf::PdfStandard::A_2b,
            args::PdfStandard::A_2u => typst_pdf::PdfStandard::A_2u,
            args::PdfStandard::A_2a => typst_pdf::PdfStandard::A_2a,
            args::PdfStandard::A_3b => typst_pdf::PdfStandard::A_3b,
            args::PdfStandard::A_3u => typst_pdf::PdfStandard::A_3u,
            args::PdfStandard::A_3a => typst_pdf::PdfStandard::A_3a,
            args::PdfStandard::A_4 => typst_pdf::PdfStandard::A_4,
            args::PdfStandard::A_4f => typst_pdf::PdfStandard::A_4f,
            args::PdfStandard::A_4e => typst_pdf::PdfStandard::A_4e,
            args::PdfStandard::UA_1 => typst_pdf::PdfStandard::UA_1,
        }
    }
}

/// The local preview watcher publishes a sidecar only after a successful export.
fn publish_map(
    world: &SystemWorld,
    config: &CompileConfig,
    build: impl FnOnce() -> (serde_json::Value, Vec<String>),
) -> StrResult<()> {
    use serde_json::json;
    use typst::World;
    use typst::syntax::{RootedPath, VirtualPath, VirtualRoot};
    let Some(path) = std::env::var_os("TYPST_PREVIEW_MAP") else { return Ok(()) };
    let Output::Path(output) = &config.output else { return Ok(()) };
    let (locations, pages) = build();
    let mut files = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut remaining = 4 * 1024 * 1024usize;
    let id = world.main();
    let main = id.vpath().get_without_slash();
    let names = locations
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|loc| loc["file"].as_str());
    for file in std::iter::once(main).chain(names) {
        if files.len() >= 128 {
            break;
        }
        if !file.ends_with(".typ") || !seen.insert(file) {
            continue;
        }
        let Ok(vpath) = VirtualPath::new(file) else { continue };
        let id = RootedPath::new(VirtualRoot::Project, vpath).intern();
        let Ok(source) = world.source(id) else { continue };
        let Some(left) = remaining.checked_sub(source.text().len()) else { continue };
        remaining = left;
        files.push(json!({"file":file,"text":source.text()}));
    }
    let meta = output.metadata().map_err(|err| eco_format!("{err}"))?;
    let time = meta
        .modified()
        .map_err(|err| eco_format!("{err}"))?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let map = json!({"version":format!("{time}-{}",meta.len()),"locations":locations,"files":files,"pages":pages});
    write_office(&Output::Path(path.into()), &serde_json::to_vec(&map).unwrap())
        .map_err(|err| eco_format!("failed to write preview index ({err})"))
}
