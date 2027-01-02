# Run against the compiled Office fixtures using desktop Word and Excel.
param([Parameter(Mandatory=$true)][string]$Directory)
$ErrorActionPreference = 'Stop'
$Directory = (Resolve-Path -LiteralPath $Directory).Path
$word = New-Object -ComObject Word.Application
try {
    $word.Visible = $false
    $word.DisplayAlerts = 0
    $word.AutomationSecurity = 3
    foreach ($name in 'office','graphics','math','math-extended','table-header','fields','branded','review','sections','captions','memo','columns','chapters') {
        $path = Join-Path $Directory "$name.docx"
        $doc = $word.Documents.Open($path, $false, $true, $false)
        try {
            $doc.Repaginate()
            if ($name -eq 'chapters') {
                $first = $doc.Sections.Item(1).Footers.Item(1)
                $second = $doc.Sections.Item(2).Footers.Item(1)
                $null = $first.Range.Fields.Update()
                $null = $second.Range.Fields.Update()
                if ($doc.Sections.Count -ne 3 -or $first.Range.Text.Trim() -cne 'i' -or
                    $second.Range.Text.Trim() -ne '1' -or !$second.PageNumbers.RestartNumberingAtSection -or
                    $doc.Sections.Item(2).PageSetup.SectionStart -ne 2 -or
                    $doc.Sections.Item(3).PageSetup.SectionStart -ne 0) { throw 'Incorrect chapter pagination' }
            }
            $pages = $doc.ComputeStatistics(2)
            $summary = [ordered]@{
                file=$name; word=$word.Version; mode=$doc.CompatibilityMode; pages=$pages; tables=$doc.Tables.Count
                equations=$doc.OMaths.Count; images=$doc.InlineShapes.Count
                footnotes=$doc.Footnotes.Count; contents=$doc.TablesOfContents.Count
                footerFields=$doc.Sections.Item(1).Footers.Item(1).Range.Fields.Count
            }
            $summary | ConvertTo-Json -Compress
            if ($name -eq 'office') {
                if ($pages -ne 2 -or $summary.tables -ne 1 -or $summary.footnotes -ne 2 -or
                    $summary.contents -ne 1 -or $summary.footerFields -ne 2) {
                    throw 'Word did not recognize the expected document structure'
                }
                $doc.TablesOfContents.Item(1).Update()
                if ($doc.TablesOfContents.Item(1).Range.Paragraphs.Count -lt 2) {
                    throw 'Table of contents update failed'
                }
            }
            if ($name -eq 'columns') {
                $box = $doc.Shapes.Item(1).TextFrame
                if ($doc.Sections.Item(1).PageSetup.TextColumns.Count -ne 2 -or
                    $box.TextRange.Text -notlike '*Editable callout*') {
                    throw 'Missing columns or text box'
                }
                $box.TextRange.Text = 'Updated'
                if ($box.TextRange.Text.Trim() -ne 'Updated') { throw 'Text box edit failed' }
                [ordered]@{file='columns';columns=2;edited=$true} | ConvertTo-Json -Compress
            }
            if ($name -eq 'memo') {
                $picture = $doc.Shapes.Item(1)
                $first = $doc.Paragraphs.Item(1).Format
                $last = $doc.Paragraphs.Item($doc.Paragraphs.Count).Format
                $previous = $doc.Paragraphs.Item($doc.Paragraphs.Count - 1).Format
                if ($picture.Left -ne 398 -or $picture.Top -ne -32 -or
                    $picture.WrapFormat.Type -ne 0 -or $picture.AlternativeText -ne 'Quarterly report' -or
                    !$first.KeepWithNext -or !$previous.KeepWithNext -or $last.KeepWithNext -or
                    !$last.KeepTogether -or !$last.WidowControl) { throw 'Anchor or pagination mismatch' }
                [ordered]@{file='memo';shapes=$doc.Shapes.Count;pagination=$true} | ConvertTo-Json -Compress
            }
            if ($name -eq 'captions') {
                $null = $doc.Fields.Update()
                $seq = @($doc.Fields | Where-Object { $_.Code.Text -match '^\s*SEQ\s' })
                $refs = @($doc.Fields | Where-Object { $_.Code.Text -match '^\s*REF\s' })
                $table = $doc.Tables.Item(1)
                if ($seq.Count -ne 2 -or $refs.Count -ne 4 -or
                    $table.Rows.Item(2).Height -ne 30 -or $table.Rows.Item(2).AllowBreakAcrossPages -or
                    $table.Cell(2,1).LeftPadding -ne 9) { throw 'Caption or table mismatch' }
                foreach ($field in $refs) {
                    if ($field.Result.Text -ne '1') { throw 'Broken caption reference' }
                }
                $null = $doc.Fields.Add($doc.Range(0,0),-1,'SEQ Figure',$false)
                # Recalculate sequences, then refresh forward references to them.
                $null = $doc.Fields.Update()
                $null = $doc.Fields.Update()
                $numbers = foreach ($field in $doc.Fields) {
                    if ($field.Code.Text.Trim().StartsWith('REF ')) { $field.Result.Text }
                }
                if (($numbers -join ',') -ne '1,2,2,1') { throw 'Stale or coupled caption counters' }
                [ordered]@{file='captions';afterInsert=$numbers} | ConvertTo-Json -Compress
            }
            if ($name -eq 'sections') {
                $first = $doc.Sections.Item(1)
                $format = $doc.Paragraphs.Item(2).Format
                $label = $doc.Paragraphs.Item(1).Range.ListFormat.ListString
                $null = $doc.Fields.Update()
                if ($doc.Sections.Count -ne 2 -or $pages -ne 3 -or
                    !$first.PageSetup.DifferentFirstPageHeaderFooter -or
                    !$first.PageSetup.OddAndEvenPagesHeaderFooter -or
                    $first.Headers.Item(2).Range.Text.Trim().Length -ne 5 -or
                    $first.Headers.Item(3).Range.Text.Trim().Length -ne 3 -or
                    $format.SpaceBefore -ne 4 -or $format.SpaceAfter -ne 8 -or
                    $format.LineSpacingRule -ne 4 -or $format.LineSpacing -ne 24 -or
                    $label -ne ([string][char]0x7b2c + '1' + [char]0x7ae0)) {
                    throw "Section or paragraph mismatch, label $label, pages $pages"
                }
            }
            if ($name -eq 'review') {
                $heading = $doc.Paragraphs.Item(1).Range
                $body = $doc.Paragraphs.Item(2).Format
                $label = $heading.ListFormat.ListString
                if ($label -ne ([string][char]0x4e00 + [char]0x3001) -or
                    $heading.Characters.Item(1).Font.Size -ne 16 -or
                    $heading.Characters.Item(1).Font.Spacing -ne 0.5 -or
                    $body.FirstLineIndent -ne 24 -or $body.SpaceAfter -ne 8) {
                    throw "Unexpected report formatting, label $label"
                }
            }
            if ($name -eq 'branded') {
                $notice = $doc.Paragraphs.Item(2).Range
                if ($notice.Font.Size -ne 13 -or $notice.Font.Bold -eq 0 -or
                    $doc.Footnotes.Count -ne 0) { throw 'Template formatting or isolation failed' }
            }
            if ($name -eq 'fields') {
                $null = $doc.Fields.Update()
                $numbers = foreach ($p in $doc.Paragraphs) {
                    $value = $p.Range.ListFormat.ListString
                    if ($value) { $value }
                }
                $refs = foreach ($f in $doc.Fields) {
                    if ($f.Code.Text -match '^\s*(REF|PAGEREF)\s') { $f.Result.Text }
                }
                if (($numbers -join ',') -ne '1,1.1,2,2.1' -or ($refs -join ',') -ne '2.1,2,1.1') {
                    throw "Word numbering or references failed ($numbers / $refs)"
                }
                # Insert a first-level paragraph in the same numbering sequence.
                $first = $doc.Paragraphs.Item(1).Range
                $first.InsertParagraphAfter()
                $second = $doc.Paragraphs.Item(2).Range
                $second.InsertBefore('New heading')
                $second.Style = -2
                $list = $doc.Paragraphs.Item(1).Range.ListFormat.ListTemplate
                $second.ListFormat.ApplyListTemplateWithLevel($list,$true,2,1,1)
                $doc.Repaginate()
                $null = $doc.Fields.Update()
                $after = foreach ($f in $doc.Fields) {
                    if ($f.Code.Text -match '^\s*REF\s') { $f.Result.Text }
                }
                if (($after -join ',') -ne '3.1,2.1') { throw "Stale heading references: $after" }
                [ordered]@{file='fields';numbering=$numbers;references=$refs;after=$after} | ConvertTo-Json -Compress
            }
            if ($name -eq 'math-extended' -and ($summary.equations -ne 6 -or
                $summary.images -ne 0)) { throw 'Expected six editable equations' }
            if ($name -eq 'math' -and $summary.equations -ne 5) { throw 'Missing Office Math' }
            if ($name -eq 'graphics' -and $summary.images -ne 4) { throw 'Missing graphics' }
            if ($name -eq 'table-header' -and ($doc.Tables.Count -ne 1 -or
                $doc.Tables.Item(1).Rows.Count -ne 41)) { throw 'Missing table rows' }
        } finally { $doc.Close(0) }
    }
    # Exercise editing on a disposable copy. Keep the original fixture intact.
    $copy = Join-Path $Directory ("edit-" + [guid]::NewGuid() + ".docx")
    Copy-Item -LiteralPath (Join-Path $Directory 'office.docx') -Destination $copy
    try {
        $doc = $word.Documents.Open($copy, $false, $false, $false)
        try {
            $doc.Range(0,0).InsertBefore("roundtrip")
            $doc.Save()
        } finally { $doc.Close(0) }
        $doc = $word.Documents.Open($copy, $false, $true, $false)
        try {
            if ($doc.Content.Text -notmatch 'roundtrip' -or $doc.Footnotes.Count -ne 2 -or
                $doc.TablesOfContents.Count -ne 1) { throw 'Word save and reopen failed' }
            [ordered]@{file='office';savedAndReopened=$true} | ConvertTo-Json -Compress
        } finally { $doc.Close(0) }
    } finally { Remove-Item -LiteralPath $copy }
} finally { $word.Quit() }

$excel = New-Object -ComObject Excel.Application
try {
    $excel.Visible = $false
    $excel.DisplayAlerts = $false
    $excel.AutomationSecurity = 3
    $book = $excel.Workbooks.Open((Join-Path $Directory 'sales.xlsx'),0,$true)
    try {
        $excel.CalculateFull()
        $old = $book.Worksheets.Item(2).Range('B2').Value2
        $book.Worksheets.Item(1).Range('B2').Value2 = 121.0
        $excel.CalculateFull()
        $new = $book.Worksheets.Item(2).Range('B2').Value2
        [ordered]@{file='sales';excel=$excel.Version;initial=$old;updated=$new} | ConvertTo-Json -Compress
        if ($old -ne 11820 -or $new -ne 11855.5) { throw 'Unexpected spreadsheet total' }
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'types.xlsx'),0,$true)
    try {
        if ($book.Worksheets.Item(1).Range('A4').HasFormula -or
            $book.Worksheets.Item(1).Range('A2').Value2 -ne '00123' -or
            $book.Worksheets.Item(2).Range('A1').MergeArea.Count -ne 4) {
            throw 'Spreadsheet type or merge mismatch'
        }
        [ordered]@{file='types';excel=$excel.Version;merged=4;literal=$true} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'charts.xlsx'),0,$true)
    try {
        $sheet = $book.Worksheets.Item(1)
        $charts = $sheet.ChartObjects()
        if ($charts.Count -ne 4) { throw 'Expected four native charts' }
        $sheet.Range('B2').Value2 = 4321.0
        $excel.CalculateFull()
        $kinds = foreach ($i in 1..4) {
            $chart = $charts.Item($i).Chart
            $series = $chart.SeriesCollection(1)
            $values = $series.Values
            if ($series.Points().Count -ne 3 -or $values.GetValue($values.GetLowerBound(0)) -ne 4321) {
                throw 'Chart did not follow the source cell'
            }
            $chart.ChartType
        }
        if (($kinds | Sort-Object) -join ',' -ne '4,5,51,57') { throw "Chart types: $kinds" }
        [ordered]@{file='charts';types=$kinds;updated=4321} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'enterprise.xlsx'),0,$true)
    try {
        $sheet = $book.Worksheets.Item(1)
        $table = $sheet.ListObjects.Item('SalesData')
        $chart = $sheet.ChartObjects(1).Chart
        $excel.CalculateFull()
        $old = $sheet.Range('B4').Value2
        $sheet.Range('B2').Value2 = 32.0
        $excel.CalculateFull()
        $new = $sheet.Range('B4').Value2
        $a = $chart.SeriesCollection(1).Values
        $b = $chart.SeriesCollection(2).Values
        if ($table.ListRows.Count -ne 2 -or !$table.ShowTotals -or $old -ne 27 -or $new -ne 47 -or
            $chart.SeriesCollection().Count -ne 2 -or $a.GetValue($a.GetLowerBound(0)) -ne 32 -or
            $b.GetValue($b.GetLowerBound(0)) -ne 7) { throw 'Table or chart update failed' }
        [ordered]@{file='enterprise';initial=$old;updated=$new;series=2} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'rules.xlsx'),0,$true)
    try {
        $sheet = $book.Worksheets.Item(1)
        $layout = $book.Worksheets.Item(2)
        $score = $sheet.Range('B2')
        if ($sheet.Range('A2').Validation.Type -ne 3 -or $score.Validation.Type -ne 1 -or
            $score.FormatConditions.Count -ne 1 -or !$score.Validation.Value -or
            !$layout.Rows.Item(3).Hidden -or !$layout.Columns.Item(2).Hidden -or
            $layout.Range('A1').Font.Size -ne 14) { throw 'Missing rules or layout' }
        $score.Value2 = 101.0
        if ($score.Validation.Value) { throw 'Out-of-range value passed validation' }
        [ordered]@{file='rules';list=$true;integer=$true;rangeChecked=$true} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'ledger.xlsx'),0,$true)
    try {
        $sheet = $book.Worksheets.Item(1)
        $page = $sheet.PageSetup
        $excel.CalculateFull()
        if ($sheet.ListObjects.Count -ne 2 -or $sheet.Range('B6').Value2 -ne 270 -or
            $sheet.Range('E6').Value2 -ne 152 -or $page.Orientation -ne 2 -or
            $page.PrintArea -ne '$A$1:$E$6' -or $page.PrintTitleRows -ne '$1:$3' -or
            $page.FitToPagesWide -ne 1) { throw 'Table layout or print settings failed' }
        [ordered]@{file='ledger';tables=2;area=$page.PrintArea;repeat=$page.PrintTitleRows} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'dashboard.xlsx'),0,$true)
    try {
        $sheet = $book.Worksheets.Item(1)
        $chart = $sheet.ChartObjects(1).Chart
        $sheet.Range('B4').Value2 = 180.0
        $excel.CalculateFull()
        $rate = $chart.SeriesCollection(2).Values
        if ($chart.SeriesCollection().Count -ne 2 -or $chart.SeriesCollection(1).ChartType -ne 51 -or
            $chart.SeriesCollection(2).ChartType -ne 4 -or $chart.SeriesCollection(2).AxisGroup -ne 2 -or
            !$sheet.Range('B6').Font.Bold -or $sheet.Range('B6').Value2 -ne 330 -or
            [math]::Abs($rate.GetValue($rate.GetLowerBound(0)) - 0.6) -gt 0.00001) {
            throw 'Combination chart or styled totals did not follow edits'
        }
        [ordered]@{file='dashboard';axes=2;updated=330;margin=0.6} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'analysis.xlsx'),0,$true)
    try {
        $book.Worksheets.Item(1).Range('C2').Value2 = 180.0
        $before = @(330,110,3)
        $after = @(390,130,3)
        foreach ($i in 0..2) {
            $sheet = $book.Worksheets.Item($i + 2)
            $pivot = $sheet.PivotTables().Item(1)
            if ($sheet.Range('B4').Value2 -ne $before[$i] -or
                $pivot.SourceData -ne 'Orders' -or !$pivot.RefreshTable() -or
                $sheet.Range('B4').Value2 -ne $after[$i]) { throw "Pivot refresh failed on sheet $i" }
        }
        $form = $book.Worksheets.Item(5)
        $form.Range('A2').Value2 = 500.0
        $excel.CalculateFull()
        if (!$form.ProtectContents -or !$form.Range('C2').Locked -or
            !$form.Range('C2').FormulaHidden -or $form.Range('C2').Value2 -ne 0.66) {
            throw 'Protected input or calculation failed'
        }
        [ordered]@{file='analysis';before=$before;after=$after;protected=$true} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'chart-gallery.xlsx'),0,$true)
    try {
        $charts = $book.Worksheets.Item(1).ChartObjects()
        $types = foreach ($i in 1..6) { $charts.Item($i).Chart.ChartType }
        if ($charts.Count -ne 6 -or ($types -join ',') -ne '1,52,58,-4120,-4151,-4169') {
            throw "Unexpected chart types $types"
        }
        [ordered]@{file='chart-gallery';types=$types} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'metrics.xlsx'),0,$true)
    try {
        $source = $book.Worksheets.Item(1)
        $pg = $source.PageSetup
        if ([math]::Abs($pg.LeftMargin - 15 * 72 / 25.4) -gt 0.1 -or
            [math]::Abs($pg.HeaderMargin - 8 * 72 / 25.4) -gt 0.1 -or
            !$pg.CenterHorizontally -or $pg.RightHeader -ne '&A' -or
            $pg.CenterFooter -notlike '*&P*&N*' -or $source.HPageBreaks.Count -ne 1) {
            throw 'Incorrect page setup or manual break'
        }
        $summary = $book.Worksheets.Item(2)
        $pivot = $summary.PivotTables().Item(1)
        if ($pivot.DataFields().Count -ne 4 -or $pivot.PageFields().Count -ne 1 -or
            $summary.Range('B7').Value2 -ne 420 -or $summary.Range('C7').Value2 -ne 105) {
            throw 'Initial pivot measures or headers are missing'
        }
        $pivot.PageFields(1).CurrentPage = $source.Range('B2').Text
        if ($summary.Range('B7').Value2 -ne 210 -or $summary.Range('D7').Value2 -ne 72 -or
            $summary.Range('E7').Value2 -ne 54) { throw 'Pivot filter failed' }
        $source.Range('C2').Value2 = 180.0
        if (!$pivot.RefreshTable() -or $summary.Range('B7').Value2 -ne 270 -or
            $summary.Range('C7').Value2 -ne 135) { throw 'Filtered pivot refresh failed' }
        [ordered]@{file='metrics';measures=4;total=420;filtered=210;refreshed=270} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'matrix.xlsx'),0,$true)
    try {
        $summary = $book.Worksheets.Item(2)
        $pivot = $summary.PivotTables().Item(1)
        $cell = $book.Worksheets.Item(3).Range('A1')
        if ($cell.Hyperlinks.Item(1).Address -ne 'https://typst.app/' -or
            $cell.Comment.Text() -notlike '*Refresh the pivot*') { throw 'Missing link or note' }
        if ($pivot.RowFields().Count -ne 2 -or $pivot.ColumnFields().Count -ne 2 -or
            $summary.Range('G8').Value2 -ne 75) { throw 'Incorrect matrix axes or total' }
        $book.Worksheets.Item(1).Range('E2').Value2 = 14.0
        if (!$pivot.RefreshTable() -or $summary.Range('G8').Value2 -ne 85) {
            throw 'Matrix refresh failed'
        }
        [ordered]@{file='matrix';rows=2;columns=2;total=75;refreshed=85;note=$true;link=$true} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
    $book = $excel.Workbooks.Open((Join-Path $Directory 'overview.xlsx'), 0, $true)
    try {
        $source = $book.Worksheets.Item(1)
        $sheet = $book.Worksheets.Item(2)
        $pivot = $sheet.PivotTables().Item(1)
        $chart = $source.ChartObjects(1).Chart
        $pic = $source.Pictures(1)
        if ($pic.Width -ne 36 -or $pic.TopLeftCell.Address() -ne '$F$1' -or
            $chart.Legend.Position -ne -4107 -or !$chart.SeriesCollection(1).HasDataLabels -or
            $chart.Axes(1,1).AxisTitle.Text -ne 'City' -or $chart.Axes(2,1).AxisTitle.Text -ne 'Sales' -or
            $chart.Axes(2,2).AxisTitle.Text -ne 'Cost') { throw 'Incorrect overview picture or chart' }
        if ($pivot.DataFields().Count -ne 3 -or $pivot.RowFields().Count -ne 2 -or
            $sheet.Range('C6').Value2 -ne 200 -or $sheet.Range('D6').Value2 -ne 50 -or
            $sheet.Range('E6').Value2 -ne 114) { throw 'Incorrect overview pivot' }
        $source.Range('C2').Value2 = 80.0
        if (!$pivot.RefreshTable() -or $sheet.Range('C6').Value2 -ne 240 -or
            $sheet.Range('D6').Value2 -ne 60 -or $sheet.Range('E6').Value2 -ne 114) {
            throw 'Overview pivot refresh failed'
        }
        [ordered]@{file='overview';measures=3;rows=2;total=200;refreshed=240;mean=60} | ConvertTo-Json -Compress
    } finally { $book.Close($false) }
} finally { $excel.Quit() }
