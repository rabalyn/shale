# Folder export to a file dataflow

The export of a folder as one PDF file, as the command line does it (`export_folder` in `src/pdf/book_export.rs`): it opens the vault, exports the folder as a book (the steps of the book export are shown with their own names, `book_export.*`) and writes the file with its folders, all or nothing. The diagram is recorded from a real run of the book tests on a temporary vault.

To regenerate it after a change: `SHALE_UPDATE_DATAFLOW=1 cargo test dev_029_dataflow_of_a_folder`, and commit the result.

<!-- dataflow:begin pdf_export_folder -->
```mermaid
sequenceDiagram
    participant cli
    participant vault
    participant export
    participant pdf
    participant file
    cli->>vault: open_vault
    cli->>export: book_export
    rect rgba(127, 127, 127, 0.12)
        cli->>vault: book_export.plan
        cli->>vault: book_export.read_notes
        loop repeated
            cli->>vault: book_export.layout_chapter
        end
        cli->>pdf: book_export.write_pdf
    end
    cli->>file: write_file
```
<!-- dataflow:end pdf_export_folder -->
