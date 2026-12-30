using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;
using System.Text.Json;

if (args.Length == 0)
{
    Console.Error.WriteLine("Pass one or more DOCX and XLSX paths.");
    return 2;
}

var validator = new OpenXmlValidator(FileFormatVersions.Office2016) { MaxNumberOfErrors = 0 };
var failed = false;
foreach (var path in args)
{
    try
    {
        using OpenXmlPackage file = Path.GetExtension(path).ToLowerInvariant() switch
        {
            ".docx" => WordprocessingDocument.Open(path, false),
            ".xlsx" => SpreadsheetDocument.Open(path, false),
            _ => throw new ArgumentException("Expected .docx or .xlsx")
        };
        var errors = validator.Validate(file).Select(error => new
        {
            error.Id, kind = error.ErrorType.ToString(), error.Description,
            part = error.Part?.Uri.ToString(), xpath = error.Path?.XPath
        }).ToArray();
        Console.WriteLine(JsonSerializer.Serialize(new { file = Path.GetFileName(path), errors }));
        failed |= errors.Length != 0;
    }
    catch (Exception ex)
    {
        Console.WriteLine(JsonSerializer.Serialize(new { file = Path.GetFileName(path), exception = ex.Message }));
        failed = true;
    }
}
return failed ? 1 : 0;
