//! Simple PDF invoice generator using the `printpdf` crate.  The PDF
//! contains a header with the invoice number, seller and client
//! information, a table with line items and totals, optional terms
//! and, if provided, a link to the unique invoice URL.  Embedding
//! QR codes is possible but omitted here to avoid complex image
//! handling; the invoice slug is printed instead.  This module
//! returns generated PDFs as a vector of bytes which can be sent
//! directly to the client.

// use chrono::{DateTime, Utc};
// use chrono::DateTime;
use crate::models::{Client, Invoice, Profile};
// use chrono::Datelike;
use printpdf::{
    BuiltinFont,
    Mm,
    PdfDocument,
    //    PdfDocumentReference
};
// use std::io::Cursor;
use std::io::BufWriter;

/// Generate a PDF representation of the given invoice.  Returns a
/// `Vec<u8>` containing the PDF data.  The PDF is created on an A4
/// page with simple text layout.  Complex styling or tables are
/// deliberately avoided to keep the implementation concise.  If you
/// require more sophisticated PDFs, consider using a templating
/// approach or HTML-to-PDF conversion.
pub fn generate_invoice_pdf(
    invoice: &Invoice,
    client: &Client,
    profile: &Profile,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    // Create a new A4 document
    let (doc, page1, layer1) = PdfDocument::new(
        format!("Invoice {}", invoice.invoice_number),
        Mm(210.0),
        Mm(297.0),
        "Layer 1",
    );
    // let current_layer = doc.get_page_mut(page1).get_layer_mut(layer1);
    let current_layer = doc.get_page(page1).get_layer(layer1);

    // Use built-in font
    let font = doc.add_builtin_font(BuiltinFont::Helvetica)?;
    let bold_font = doc.add_builtin_font(BuiltinFont::HelveticaBold)?;
    // Write invoice header
    let top_margin = 285.0;
    current_layer.use_text(
        format!("Invoice #{}", invoice.invoice_number),
        20.0,
        Mm(10.0),
        Mm(top_margin),
        &bold_font,
    );
    current_layer.use_text(
        format!("Date: {}", invoice.date.date_naive().format("%Y-%m-%d")),
        12.0,
        Mm(10.0),
        Mm(top_margin - 10.0),
        &font,
    );
    current_layer.use_text(
        format!(
            "Due Date: {}",
            invoice
                .due_date
                .map(|d| d.date_naive().format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| "-".into())
        ),
        12.0,
        Mm(10.0),
        Mm(top_margin - 17.0),
        &font,
    );
    // Seller info
    current_layer.use_text("Seller:", 14.0, Mm(10.0), Mm(top_margin - 30.0), &bold_font);
    let seller_y = top_margin - 38.0;
    let seller_lines = vec![
        profile.seller_info.company_name.clone(),
        profile.seller_info.address.clone(),
        format!("Email: {}", profile.seller_info.email),
        format!("Phone: {}", profile.seller_info.phone),
        profile
            .seller_info
            .tax_id
            .as_ref()
            .map(|t| format!("Tax ID: {}", t))
            .unwrap_or_default(),
    ];
    let mut offset = 0.0;
    for line in seller_lines.into_iter().filter(|l| !l.is_empty()) {
        current_layer.use_text(line, 10.0, Mm(10.0), Mm(seller_y - offset), &font);
        offset += 6.0;
    }
    // Client info
    current_layer.use_text(
        "Bill To:",
        14.0,
        Mm(110.0),
        Mm(top_margin - 30.0),
        &bold_font,
    );
    let client_y = top_margin - 38.0;
    let client_lines = vec![
        client.name.clone(),
        client.address.clone().unwrap_or_default(),
        format!("Email: {}", client.email),
        client
            .phone
            .as_ref()
            .map(|p| format!("Phone: {}", p))
            .unwrap_or_default(),
    ];
    let mut offset = 0.0;
    for line in client_lines.into_iter().filter(|l| !l.is_empty()) {
        current_layer.use_text(line, 10.0, Mm(110.0), Mm(client_y - offset), &font);
        offset += 6.0;
    }
    // Line items header
    let table_start_y = 200.0;
    current_layer.use_text("Description", 12.0, Mm(10.0), Mm(table_start_y), &bold_font);
    current_layer.use_text("Qty", 12.0, Mm(120.0), Mm(table_start_y), &bold_font);
    current_layer.use_text("Unit", 12.0, Mm(140.0), Mm(table_start_y), &bold_font);
    current_layer.use_text("Total", 12.0, Mm(170.0), Mm(table_start_y), &bold_font);
    // Line items rows
    let mut y = table_start_y - 8.0;
    for item in &invoice.items {
        current_layer.use_text(&item.description, 10.0, Mm(10.0), Mm(y), &font);
        current_layer.use_text(format!("{}", item.quantity), 10.0, Mm(120.0), Mm(y), &font);
        current_layer.use_text(
            format!("{:.2}", item.unit_price),
            10.0,
            Mm(140.0),
            Mm(y),
            &font,
        );
        current_layer.use_text(
            format!("{:.2}", item.total()),
            10.0,
            Mm(170.0),
            Mm(y),
            &font,
        );
        y -= 6.0;
    }
    // Totals summary
    current_layer.use_text(
        format!("Subtotal: {:.2}", invoice.total),
        12.0,
        Mm(140.0),
        Mm(y - 6.0),
        &bold_font,
    );
    // Terms
    if let Some(ref terms) = invoice.terms {
        current_layer.use_text("Terms:", 12.0, Mm(10.0), Mm(y - 20.0), &bold_font);
        let terms_y = y - 28.0;
        // Wrap terms into multiple lines if necessary (rudimentary)
        let max_line_len = 80;
        let mut curr_y = terms_y;
        for chunk in terms.chars().collect::<Vec<_>>().chunks(max_line_len) {
            let s: String = chunk.iter().collect();
            current_layer.use_text(s, 8.0, Mm(10.0), Mm(curr_y), &font);
            curr_y -= 5.0;
        }
    }
    // Unique URL slug printed at bottom for mobile scanning
    current_layer.use_text(
        format!("View online: /invoice/{}", invoice.unique_url),
        8.0,
        Mm(10.0),
        Mm(15.0),
        &font,
    );
    // Save to memory
    let mut buffer = Vec::new();
    {
        // doc.save(&mut Cursor::new(&mut buffer))?;
        let mut writer = BufWriter::new(&mut buffer);
        doc.save(&mut writer)?;
    }
    Ok(buffer)
}
