use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;


// ---------- Comments ---------- -start
// ---------- Comments ---------- -start
// ---------- Comments ---------- -start
// models/comment.rs (or inside models.rs)
// use chrono::{DateTime, Utc};
// use serde::{Deserialize, Serialize};
// use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comment {
    pub id: Uuid,
    pub file_id: Uuid,
    pub user_id: String, // ← String to match Claims.sub
    pub page: i32,
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub is_public: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Comment {
    pub fn new(
        file_id: Uuid,
        user_id: String, // ← String
        page: i32,
        x: f32,
        y: f32,
        text: String,
        is_public: bool,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            file_id,
            user_id,
            page,
            x,
            y,
            text,
            is_public,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }
}
// ---------- Comments ---------- -end
// ---------- Comments ---------- -end
// ---------- Comments ---------- -end



/// Represents seller information associated with a profile.  Each profile
/// corresponds to a set of business details for a freelancer or company.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SellerInfo {
    /// The company or freelancer name.
    pub company_name: String,
    /// Street address (optional).
    pub address: String,
    /// Contact email address.
    pub email: String,
    /// Contact phone number.
    pub phone: String,
    /// Optional tax identification number or VAT registration.
    pub tax_id: Option<String>,
}

impl Default for SellerInfo {
    fn default() -> Self {
        SellerInfo {
            company_name: String::new(),
            address: String::new(),
            email: String::new(),
            phone: String::new(),
            tax_id: None,
        }
    }
}

/// A Profile defines a set of seller information and provides a counter
/// for generating sequential invoice numbers.  Profiles enable a single
/// user to maintain multiple businesses or freelance identities in one
/// system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: Uuid,
    pub name: String,
    pub seller_info: SellerInfo,
    /// Next invoice number to assign.  Invoice numbers are formatted
    /// elsewhere; this counter ensures uniqueness per profile.
    pub next_invoice_number: u64,
    /// Created timestamp.
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Profile {
    pub fn new(name: String, seller_info: SellerInfo) -> Self {
        let now = Utc::now();
        Profile {
            id: Uuid::new_v4(),
            name,
            seller_info,
            next_invoice_number: 1,
            created_at: now,
            updated_at: now,
        }
    }
}

/// A Client is a customer associated with a given profile.  Each client
/// belongs to exactly one profile; profiles can have many clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Client {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
    pub email: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Client {
    pub fn new(
        profile_id: Uuid,
        name: String,
        email: String,
        phone: Option<String>,
        address: Option<String>,
    ) -> Self {
        let now = Utc::now();
        Client {
            id: Uuid::new_v4(),
            profile_id,
            name,
            email,
            phone,
            address,
            created_at: now,
            updated_at: now,
        }
    }
}

/// A line item within a quote or invoice.  Contains a description,
/// quantity and unit price.  The total amount is computed as quantity
/// multiplied by unit price.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineItem {
    pub description: String,
    pub quantity: f64,
    pub unit_price: f64,
}

impl LineItem {
    pub fn total(&self) -> f64 {
        self.quantity * self.unit_price
    }
}

/// Status of a quote as it moves through the sales pipeline.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum QuoteStatus {
    Draft,
    Sent,
    Approved,
}

/// A sales quote sent to a client.  Quotes can be approved and
/// converted into invoices.  Quotes are immutable once approved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quote {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub client_id: Uuid,
    pub date: DateTime<Utc>,
    pub due_date: Option<DateTime<Utc>>,
    pub items: Vec<LineItem>,
    pub terms: Option<String>,
    pub status: QuoteStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Quote {
    pub fn new(
        profile_id: Uuid,
        client_id: Uuid,
        items: Vec<LineItem>,
        terms: Option<String>,
        due_date: Option<DateTime<Utc>>,
    ) -> Self {
        let now = Utc::now();
        Quote {
            id: Uuid::new_v4(),
            profile_id,
            client_id,
            date: now,
            due_date,
            items,
            terms,
            status: QuoteStatus::Draft,
            created_at: now,
            updated_at: now,
        }
    }

    // pub fn total(&self) -> f64 {
    //    self.items.iter().map(|i| i.total()).sum()
    // }
}

/// Status of an invoice.  Unpaid invoices may be partially paid or not at
/// all; paid invoices are fully settled.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum InvoiceStatus {
    Unpaid,
    Paid,
}

/// Represents a file stored in the system.  A file entry describes
/// metadata about user‑uploaded documents (receipts, agreements, etc.)
/// and the folder it belongs to.  The actual file bytes are stored
/// on disk under `data/files`.  Entries are persisted in the
/// database for quick lookup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: Uuid,
    /// Name of the file including extension.
    pub name: String,
    /// Optional folder name.  Files grouped by folder appear in the
    /// file manager interface.  Use `None` for the root folder.
    pub folder: Option<String>,
    /// Size in bytes.
    pub size: u64,
    /// Optional tag or category derived from the file type or user
    /// input (e.g. "Contract", "Receipt").
    pub tag: Option<String>,
    /// Creation timestamp.
    pub created_at: DateTime<Utc>,
    /// Relative filesystem path where the file is stored.  This path
    /// is used internally to locate the file for download and should
    /// not be exposed directly in the API.
    pub path: String,
}

impl FileEntry {
    /// Construct a new `FileEntry` from parameters.  The `id` and
    /// `created_at` fields are automatically generated.
    pub fn new(
        name: String,
        folder: Option<String>,
        size: u64,
        tag: Option<String>,
        path: String,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            folder,
            size,
            tag,
            created_at: Utc::now(),
            path,
        }
    }
}

/// An invoice generated from a quote or created manually.  Contains
/// billing information and a unique URL that can be shared with the
/// client.  A QR code is generated pointing at this URL to allow
/// immediate access on mobile devices.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invoice {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub client_id: Uuid,
    pub quote_id: Option<Uuid>,
    pub invoice_number: String,
    pub date: DateTime<Utc>,
    pub due_date: Option<DateTime<Utc>>,
    pub items: Vec<LineItem>,
    pub terms: Option<String>,
    pub status: InvoiceStatus,
    pub total: f64,
    /// A globally unique and opaque URL slug used to view the invoice.
    pub unique_url: String,
    /// Path on disk to a generated QR code image (PNG) or a base64-encoded
    /// representation.  Storing the path instead of the data keeps the
    /// database small.
    pub qr_code_path: Option<String>,
    pub svg_qr_code_path: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Invoice {
    pub fn new(
        profile_id: Uuid,
        client_id: Uuid,
        quote_id: Option<Uuid>,
        invoice_number: String,
        items: Vec<LineItem>,
        terms: Option<String>,
        due_date: Option<DateTime<Utc>>,
        unique_url: String,
        qr_code_path: Option<String>,
        svg_qr_code_path: Option<String>,
    ) -> Self {
        let now = Utc::now();
        let total: f64 = items.iter().map(|i| i.total()).sum();
        Invoice {
            id: Uuid::new_v4(),
            profile_id,
            client_id,
            quote_id,
            invoice_number,
            date: now,
            due_date,
            items,
            terms,
            status: InvoiceStatus::Unpaid,
            total,
            unique_url,
            qr_code_path,
            svg_qr_code_path,
            created_at: now,
            updated_at: now,
        }
    }
}

/// Global settings controlling authentication and other runtime
/// configuration.  The seller profiles list identifies which
/// profiles a user may access.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub jwt_secret: String,
    pub issuer: String,
    pub seller_profiles: Vec<Uuid>,
}

/// Represents a user account.  Users can authenticate via username and
/// password.  The password is stored as a SHA‑256 hash encoded as
/// hexadecimal.  In a real system you should use a strong password
/// hashing algorithm (e.g. Argon2 or bcrypt) but SHA‑256 is used
/// here for brevity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

impl User {
    pub fn new(username: String, password_hash: String) -> Self {
        User {
            id: Uuid::new_v4(),
            username,
            password_hash,
            created_at: Utc::now(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            jwt_secret: "change_me".into(),
            issuer: "quote_invoice_maker".into(),
            seller_profiles: Vec::new(),
        }
    }
}
