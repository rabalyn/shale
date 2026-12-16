//! The limits of the reader (DIO-010). A draw.io file is hostile input: every size, count and depth the reader accepts is a field of
//! [`Limits`] (counts of cells and attributes, sizes of texts and labels, depths), and [`Limits::STANDARD`] is what the add-on runs with. A test passes a small `Limits` to meet a limit with a small input.

/// Everything the reader bounds. A value over a limit is an error with a sentence for the person (DIO-019), except the lengths of texts,
/// which are cut and noted (DIO-018, DIO-038).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The size of the file in bytes.
    pub file_bytes: usize,
    /// The bytes that all pages together may unpack to (inflated, percent-decoded, or cut out of a plain file).
    pub unpacked_bytes: usize,
    /// The pages of one file.
    pub pages: usize,
    /// The cells of one page, the root cell and the layers included.
    pub cells_per_page: usize,
    /// How deep elements may nest in a document that is read in full.
    pub xml_depth: usize,
    /// How many nodes (elements, texts, comments) roxmltree may build for one document.
    pub xml_nodes: u32,
    /// How many cells all pages of a file may have together (each page is also held to `cells_per_page`).
    pub cells_per_file: usize,
    /// How many attributes one start tag may have (roxmltree compares each attribute with the ones before it).
    pub attributes_per_element: usize,
    /// How many attributes all the XML of a file may have together: the file itself and every page, counted in one running tally.
    pub attributes_per_file: usize,
    /// How many namespace declarations (`xmlns`, `xmlns:…`) one XML document may have.
    pub namespaces_per_document: usize,
    /// The length of the resulting text of a label, and of a tooltip, a link, a name or any other attribute, in characters; longer texts are cut.
    pub text_chars: usize,
    /// The length of the source of a label (`value` or `label`, with its HTML) in characters; longer sources are cut. Larger than
    /// `text_chars` because HTML pasted from a browser has much more markup than text.
    pub label_source_chars: usize,
    /// The length of a style string in characters; a longer one is dropped. Larger than `text_chars` because a style can hold an image.
    pub style_chars: usize,
    /// How many parents a cell may have above it; a deeper cell is moved to the first layer.
    pub parent_depth: usize,
    /// The waypoints of one edge; more are dropped.
    pub points_per_edge: usize,
    /// How deep the tags of an HTML label may nest.
    pub label_depth: usize,
}

impl Limits {
    /// The limits of the add-on (DIO-010): a file of 32 MiB, 128 MiB unpacked over all pages, 200 pages, 20,000 cells per page.
    pub const STANDARD: Limits = Limits {
        file_bytes: 32 * 1024 * 1024,
        unpacked_bytes: 128 * 1024 * 1024,
        pages: 200,
        cells_per_page: 20_000,
        xml_depth: 64,
        xml_nodes: 2_000_000,
        cells_per_file: 200_000,
        attributes_per_element: 1_000,
        attributes_per_file: 2_000_000,
        namespaces_per_document: 100,
        text_chars: 10_000,
        label_source_chars: 100_000,
        style_chars: 1024 * 1024,
        parent_depth: 64,
        points_per_edge: 1_000,
        label_depth: 64,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Limits::STANDARD
    }
}
