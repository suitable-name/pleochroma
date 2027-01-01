//! The types and names of what the page offers as downloads (`platform::out::download`).

use pleochroma_formats::native::design::DESIGN_MIME_TYPE;

/// MIME type of a `.asc` download.
pub const MIME_ASC: &str = "text/plain;charset=utf-8";
/// MIME type of a `.psdd` design file download.
pub const MIME_DESIGN: &str = DESIGN_MIME_TYPE;
/// MIME type of the cutting sheet.
pub const MIME_HTML: &str = "text/html;charset=utf-8";
/// MIME type of the cutting sheet as a PDF.
pub const MIME_PDF: &str = "application/pdf";
/// MIME type of the diagram.
pub const MIME_PNG: &str = "image/png";

/// The page with the licenses of the fonts the app carries; the build serves it, and the texts it links to, next to the page.
pub const LICENSES_URL: &str = "licenses.html";
