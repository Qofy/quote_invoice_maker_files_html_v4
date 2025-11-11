use crate::models::{Comment, Client, FileEntry, Invoice, Profile, Quote, Settings};
use crate::models::{InvoiceStatus, QuoteStatus};
use chrono::Utc;
// use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{de::DeserializeOwned, Serialize};
use sled::IVec;
use std::path::Path;
use uuid::Uuid;
// use crate::models::Comment;  //models/comment.rs
use std::str; // comments

/// Custom error type for database operations.
#[derive(thiserror::Error, Debug)]
pub enum DbError {
    #[error("sled error: {0}")]
    Sled(#[from] sled::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("not found")]
    NotFound,
    #[error("already exists")]
    AlreadyExists,     // NEW
}
/// A wrapper around multiple sled trees used to persist application state.  A
/// single sled database can contain many logical trees identified by name.
pub struct Database {
    #[allow(dead_code)]
    db: sled::Db,
    profiles: sled::Tree,
    clients: sled::Tree,
    quotes: sled::Tree,
    invoices: sled::Tree,
    settings: sled::Tree,
    users: sled::Tree,
    files: sled::Tree,
    /// A mutex guarding operations that must be atomic across multiple trees
    /// (such as incrementing invoice numbers).  Sled transactions are used
    /// when available but not all operations are transactional.
    lock: Mutex<()>,
    // lock: Mutex::new(()),
    // in struct Database   //     comments
    comments: sled::Tree,
    file_visibility: sled::Tree,
    shares: sled::Tree,
}
// models
#[derive(serde::Serialize)]
pub struct FolderSummary {
    pub folder: String,
    pub deep_files: u64,
    pub deep_size: u64,
}
impl Database {
    // 2b) sled DB helper (assumes FileEntry { id, name, size, folder: Option<String>, ... } and you can iterate all files)
    //
    pub fn folders_summary(&self) -> Result<Vec<FolderSummary>, DbError> {
        // collect all files with (folder,size)
        let mut all_files: Vec<(String, u64)> = Vec::new();
        for kv in self.files.iter() {
            let (_k, v) = kv?;
            let f: FileEntry = serde_json::from_slice(&v)?;
            let folder = f.folder.clone().unwrap_or_else(|| "All".to_string());
            let size = f.size as u64;
            all_files.push((folder, size));
        }
        // gather all known folders (including explicit empty markers)
        let mut folders: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (folder, _) in &all_files { folders.insert(folder.clone()); }
        for kv in self.settings.scan_prefix("folder::") {
            let (k, _v) = kv?;
            let key = String::from_utf8(k.to_vec()).unwrap_or_default();
            if let Some(name) = key.strip_prefix("folder::") {
                folders.insert(name.to_string());
            }
        }
        // deep aggregate: a file in "A/B" contributes to "A" and "A/B"
        use std::collections::HashMap;
        let mut map: HashMap<String, (u64,u64)> = HashMap::new();
        for (folder, size) in all_files {
            // split hierarchical path "A/B/C"
            let parts: Vec<&str> = folder.split('/').collect();
            for i in 1..=parts.len() {
                let sub = parts[..i].join("/");
                let entry = map.entry(sub).or_insert((0,0));
                entry.0 += 1;
                entry.1 += size;
            }
        }
        // ensure empty folders appear with zeros
        for f in folders { map.entry(f).or_insert((0,0)); }

        let mut out: Vec<FolderSummary> = map.into_iter().map(|(folder,(cnt, sz))| FolderSummary {
            folder, deep_files: cnt, deep_size: sz
        }).collect();
        out.sort_by(|a,b| a.folder.cmp(&b.folder));
        Ok(out)
    }
    /// Open (or create) a new database at the given path.  The caller is
    /// responsible for ensuring that the path exists and is writable.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, DbError> {
        let db = sled::open(path)?;
        let profiles = db.open_tree("profiles")?;
        let clients = db.open_tree("clients")?;
        let quotes = db.open_tree("quotes")?;
        let invoices = db.open_tree("invoices")?;
        let settings = db.open_tree("settings")?;
        let users = db.open_tree("users")?;
        let files = db.open_tree("files")?;
        // in Database::open(...)
        let comments = db.open_tree("comments")?;
        let file_visibility = db.open_tree("file_visibility")?;
        let shares = db.open_tree("shares")?;
        Ok(Database {
            db,
            profiles,
            clients,
            quotes,
            invoices,
            settings,
            users,
            files,
            lock: Mutex::new(()),
            comments,
            file_visibility,
            shares,
        })
    }

    // ---------- Comments ---------- start
    // ---------- Comments ---------- start
    // ---------- Comments ---------- start
    // use crate::models::Comment;
    // use uuid::Uuid;
    // use std::str;

    pub fn upsert_comment(&self, c: &Comment) -> Result<(), DbError> {
        let k = format!("{}:{}", c.file_id, c.id);
        let v = Self::serialize(c)?;
        self.comments.insert(k.as_bytes(), v)?;
        Ok(())
    }

    pub fn delete_comment(&self, file_id: &Uuid, comment_id: &Uuid) -> Result<Comment, DbError> {
        let k = format!("{}:{}", file_id, comment_id);
        let old = self.comments.remove(k.as_bytes())?;
        Self::deserialize(old)
    }

    /// If `viewer` is Some(uid_str) include viewer's private comments; else only public.
    pub fn list_comments_scoped(
        &self,
        file_id: &Uuid,
        viewer: Option<&str>,
    ) -> Result<Vec<Comment>, DbError> {
        let prefix = format!("{}:", file_id);
        let mut out = Vec::new();
        for kv in self.comments.scan_prefix(prefix.as_bytes()) {
            let (_k, v) = kv?;
            let c: Comment = serde_json::from_slice(&v)?;
            let include = if let Some(uid) = viewer {
                c.is_public || c.user_id == uid
            } else {
                c.is_public
            };
            if include {
                out.push(c);
            }
        }
        out.sort_by_key(|c| c.created_at);
        Ok(out)
    }

    pub fn set_file_public(&self, file_id: &Uuid, public: bool) -> Result<(), DbError> {
        self.file_visibility.insert(file_id.to_string().as_bytes(), if public { b"1" } else { b"0" })?;
        Ok(())
    }

    pub fn is_file_public(&self, file_id: &Uuid) -> Result<bool, DbError> {
        let v = self.file_visibility.get(file_id.to_string())?;
        Ok(matches!(v.as_deref(), Some(b"1")))
    }

    // ---------- Comments ---------- end
    // ---------- Comments ---------- end
    // ---------- Comments ---------- end

    /// Internal helper to serialize a value into bytes.
    fn serialize<T: Serialize>(value: &T) -> Result<Vec<u8>, DbError> {
        let bytes = serde_json::to_vec(value)?;
        Ok(bytes)
    }

    /// Internal helper to deserialize bytes into a value.
    fn deserialize<T: DeserializeOwned>(bytes: Option<IVec>) -> Result<T, DbError> {
        match bytes {
            Some(b) => Ok(serde_json::from_slice(&b)?),
            None => Err(DbError::NotFound),
        }
    }

    /// Insert or update a profile.
    pub fn upsert_profile(&self, profile: &Profile) -> Result<(), DbError> {
        let key = profile.id.to_string();
        let bytes = Self::serialize(profile)?;
        self.profiles.insert(key, bytes)?;
        Ok(())
    }

    /// Get a profile by id.
    pub fn get_profile(&self, id: &Uuid) -> Result<Profile, DbError> {
        let bytes = self.profiles.get(id.to_string())?;
        let profile: Profile = Self::deserialize(bytes)?;
        Ok(profile)
    }

    /// Delete a profile.  Deleting a profile cascades to its clients, quotes
    /// and invoices.  This prevents orphaned records.
    pub fn delete_profile(&self, id: &Uuid) -> Result<(), DbError> {
        let _guard = self.lock.lock();
        // Remove profile itself
        self.profiles.remove(id.to_string())?;
        // Remove related clients
        let client_ids: Vec<Uuid> = self
            .clients
            .iter()
            .values()
            .filter_map(|res| res.ok())
            .filter_map(|val| {
                let c: Client = serde_json::from_slice(&val).ok()?;
                if &c.profile_id == id {
                    Some(c.id)
                } else {
                    None
                }
            })
            .collect();
        for cid in client_ids {
            self.delete_client(&cid)?;
        }
        // Remove quotes
        let quote_ids: Vec<Uuid> = self
            .quotes
            .iter()
            .values()
            .filter_map(|res| res.ok())
            .filter_map(|val| {
                let q: Quote = serde_json::from_slice(&val).ok()?;
                if &q.profile_id == id {
                    Some(q.id)
                } else {
                    None
                }
            })
            .collect();
        for qid in quote_ids {
            self.delete_quote(&qid)?;
        }
        // Remove invoices
        let inv_ids: Vec<Uuid> = self
            .invoices
            .iter()
            .values()
            .filter_map(|res| res.ok())
            .filter_map(|val| {
                let inv: Invoice = serde_json::from_slice(&val).ok()?;
                if &inv.profile_id == id {
                    Some(inv.id)
                } else {
                    None
                }
            })
            .collect();
        for iid in inv_ids {
            self.delete_invoice(&iid)?;
        }
        Ok(())
    }

    /// List all profiles.
    pub fn list_profiles(&self) -> Result<Vec<Profile>, DbError> {
        let mut profiles = Vec::new();
        for res in self.profiles.iter().values() {
            let val = res?;
            let p: Profile = serde_json::from_slice(&val)?;
            profiles.push(p);
        }
        Ok(profiles)
    }

    /// Insert or update a client.
    pub fn upsert_client(&self, client: &Client) -> Result<(), DbError> {
        let key = client.id.to_string();
        let bytes = Self::serialize(client)?;
        self.clients.insert(key, bytes)?;
        Ok(())
    }

    /// Get a client by id.
    pub fn get_client(&self, id: &Uuid) -> Result<Client, DbError> {
        let bytes = self.clients.get(id.to_string())?;
        let client: Client = Self::deserialize(bytes)?;
        Ok(client)
    }

    /// Delete a client and associated quotes/invoices.  Quotes and invoices
    /// belonging to this client are removed to prevent orphaned records.
    pub fn delete_client(&self, id: &Uuid) -> Result<(), DbError> {
        let _guard = self.lock.lock();
        // Remove client
        self.clients.remove(id.to_string())?;
        // Remove quotes
        let quote_ids: Vec<Uuid> = self
            .quotes
            .iter()
            .values()
            .filter_map(|res| res.ok())
            .filter_map(|val| {
                let q: Quote = serde_json::from_slice(&val).ok()?;
                if &q.client_id == id {
                    Some(q.id)
                } else {
                    None
                }
            })
            .collect();
        for qid in quote_ids {
            self.delete_quote(&qid)?;
        }
        // Remove invoices
        let inv_ids: Vec<Uuid> = self
            .invoices
            .iter()
            .values()
            .filter_map(|res| res.ok())
            .filter_map(|val| {
                let inv: Invoice = serde_json::from_slice(&val).ok()?;
                if &inv.client_id == id {
                    Some(inv.id)
                } else {
                    None
                }
            })
            .collect();
        for iid in inv_ids {
            self.delete_invoice(&iid)?;
        }
        Ok(())
    }

    /// List all clients optionally filtered by profile id or a search query.
    pub fn list_clients(
        &self,
        profile_id: Option<&Uuid>,
        query: Option<&str>,
    ) -> Result<Vec<Client>, DbError> {
        let mut result = Vec::new();
        let q = query.map(|s| s.to_lowercase());
        for res in self.clients.iter().values() {
            let val = res?;
            let client: Client = serde_json::from_slice(&val)?;
            if let Some(pid) = profile_id {
                if &client.profile_id != pid {
                    continue;
                }
            }
            if let Some(ref query_lower) = q {
                let haystack = format!(
                    "{} {} {} {}",
                    client.name,
                    client.email,
                    client.phone.as_deref().unwrap_or(""),
                    client.address.as_deref().unwrap_or("")
                );
                if !haystack.to_lowercase().contains(query_lower) {
                    continue;
                }
            }
            result.push(client);
        }
        Ok(result)
    }

    /// Insert or update a quote.
    pub fn upsert_quote(&self, quote: &Quote) -> Result<(), DbError> {
        let key = quote.id.to_string();
        let bytes = Self::serialize(quote)?;
        self.quotes.insert(key, bytes)?;
        Ok(())
    }

    /// Get quote by id.
    pub fn get_quote(&self, id: &Uuid) -> Result<Quote, DbError> {
        let bytes = self.quotes.get(id.to_string())?;
        let quote: Quote = Self::deserialize(bytes)?;
        Ok(quote)
    }

    /// Delete quote by id.
    pub fn delete_quote(&self, id: &Uuid) -> Result<(), DbError> {
        self.quotes.remove(id.to_string())?;
        Ok(())
    }

    /// List quotes optionally filtered by profile or client and search query.
    pub fn list_quotes(
        &self,
        profile_id: Option<&Uuid>,
        client_id: Option<&Uuid>,
        status: Option<QuoteStatus>,
        query: Option<&str>,
    ) -> Result<Vec<Quote>, DbError> {
        let q = query.map(|s| s.to_lowercase());
        let mut result = Vec::new();
        for res in self.quotes.iter().values() {
            let val = res?;
            let quote: Quote = serde_json::from_slice(&val)?;
            if let Some(pid) = profile_id {
                if &quote.profile_id != pid {
                    continue;
                }
            }
            if let Some(cid) = client_id {
                if &quote.client_id != cid {
                    continue;
                }
            }
            if let Some(status_filter) = &status {
                if &quote.status != status_filter {
                    continue;
                }
            }
            if let Some(ref query_lower) = q {
                // Search in terms and items descriptions
                let mut haystack = quote.terms.clone().unwrap_or_default();
                for item in &quote.items {
                    haystack.push_str(&format!(" {}", item.description));
                }
                if !haystack.to_lowercase().contains(query_lower) {
                    continue;
                }
            }
            result.push(quote);
        }
        Ok(result)
    }

    /// Insert or update an invoice.
    pub fn upsert_invoice(&self, invoice: &Invoice) -> Result<(), DbError> {
        let key = invoice.id.to_string();
        let bytes = Self::serialize(invoice)?;
        self.invoices.insert(key, bytes)?;
        Ok(())
    }

    /// Get invoice by id.
    pub fn get_invoice(&self, id: &Uuid) -> Result<Invoice, DbError> {
        let bytes = self.invoices.get(id.to_string())?;
        let invoice: Invoice = Self::deserialize(bytes)?;
        Ok(invoice)
    }

    /// Delete invoice.
    pub fn delete_invoice(&self, id: &Uuid) -> Result<(), DbError> {
        self.invoices.remove(id.to_string())?;
        Ok(())
    }

    /// List invoices optionally filtered by profile, client, status or search query.
    pub fn list_invoices(
        &self,
        profile_id: Option<&Uuid>,
        client_id: Option<&Uuid>,
        status: Option<InvoiceStatus>,
        query: Option<&str>,
    ) -> Result<Vec<Invoice>, DbError> {
        let q = query.map(|s| s.to_lowercase());
        let mut result = Vec::new();
        for res in self.invoices.iter().values() {
            let val = res?;
            let invoice: Invoice = serde_json::from_slice(&val)?;
            if let Some(pid) = profile_id {
                if &invoice.profile_id != pid {
                    continue;
                }
            }
            if let Some(cid) = client_id {
                if &invoice.client_id != cid {
                    continue;
                }
            }
            if let Some(status_filter) = &status {
                if &invoice.status != status_filter {
                    continue;
                }
            }
            if let Some(ref query_lower) = q {
                let mut haystack = invoice.invoice_number.clone();
                haystack.push_str(&format!(" {}", invoice.unique_url));
                haystack.push_str(&format!(" {}", invoice.total));
                if !haystack.to_lowercase().contains(query_lower) {
                    continue;
                }
            }
            result.push(invoice);
        }
        Ok(result)
    }

    /// Get invoice by unique URL slug.  Returns Err(NotFound) if not found.
    pub fn get_invoice_by_slug(&self, slug: &str) -> Result<Invoice, DbError> {
        for res in self.invoices.iter().values() {
            let val = res?;
            let invoice: Invoice = serde_json::from_slice(&val)?;
            if invoice.unique_url == slug {
                return Ok(invoice);
            }
        }
        Err(DbError::NotFound)
    }

    /// Mark an invoice as paid.  Updates status and updated_at.
    pub fn mark_invoice_paid(&self, id: &Uuid) -> Result<Invoice, DbError> {
        let mut invoice = self.get_invoice(id)?;
        invoice.status = InvoiceStatus::Paid;
        invoice.updated_at = Utc::now();
        self.upsert_invoice(&invoice)?;
        Ok(invoice)
    }

    /// Persist settings.
    pub fn save_settings(&self, settings: &Settings) -> Result<(), DbError> {
        let bytes = Self::serialize(settings)?;
        self.settings.insert("settings", bytes)?;
        Ok(())
    }

    /// Load settings; returns default settings if none exist.
    pub fn load_settings(&self) -> Result<Settings, DbError> {
        let bytes = self.settings.get("settings")?;
        match bytes {
            Some(b) => Ok(serde_json::from_slice(&b)?),
            None => Ok(Settings::default()),
        }
    }

    /// Generate a new invoice number for a profile.  Invoice numbers are
    /// sequential and padded to six digits.  This method is guarded by
    /// a mutex to ensure atomicity.
    pub fn generate_invoice_number(&self, profile_id: &Uuid) -> Result<String, DbError> {
        let _guard = self.lock.lock();
        let mut profile = self.get_profile(profile_id)?;
        let number = profile.next_invoice_number;
        profile.next_invoice_number += 1;
        profile.updated_at = Utc::now();
        self.upsert_profile(&profile)?;
        Ok(format!("{:06}", number))
    }

    /// Convert a quote into an invoice.  Generates a unique URL slug and
    /// invoice number.  Does not persist the invoice; the caller must
    /// insert it via upsert_invoice.  The quote status is updated to
    /// Approved.
    pub fn convert_quote_to_invoice(&self, quote_id: &Uuid) -> Result<Invoice, DbError> {
        let mut quote = self.get_quote(quote_id)?;
        quote.status = QuoteStatus::Approved;
        quote.updated_at = Utc::now();
        self.upsert_quote(&quote)?;
        // Generate invoice number
        let invoice_number = self.generate_invoice_number(&quote.profile_id)?;
        // Unique slug: use uuid part without hyphens
        // let slug = Uuid::new_v4().simple().to_string();
        let slug = Uuid::new_v4().to_string(); //  plain UUID string without hyphens (same effect as the old to_simple), simple()
                                               // Create invoice
        let invoice = Invoice::new(
            quote.profile_id,
            quote.client_id,
            Some(quote.id),
            invoice_number,
            quote.items.clone(),
            quote.terms.clone(),
            quote.due_date,
            slug,
            None,
            None,
        );
        Ok(invoice)
    }

    /// Export the contents of the database into a JSON string.  This is
    /// useful for backup and migration.  The resulting JSON includes
    /// profiles, clients, quotes, invoices and settings.
    pub fn export_json(&self) -> Result<String, DbError> {
        let data = serde_json::json!({
            "profiles": self.list_profiles()?,
            "clients": self.list_clients(None, None)?,
            "quotes": self.list_quotes(None, None, None, None)?,
            "invoices": self.list_invoices(None, None, None, None)?,
            "settings": self.load_settings()?,
            "users": self.list_users()?,
        });
        Ok(serde_json::to_string_pretty(&data)?)
    }

    /// Import data from a JSON string.  Existing data will be overwritten.
    pub fn import_json(&self, json_str: &str) -> Result<(), DbError> {
        let data: serde_json::Value = serde_json::from_str(json_str)?;
        let profiles: Vec<Profile> =
            serde_json::from_value(data.get("profiles").cloned().unwrap_or_default())?;
        let clients: Vec<Client> =
            serde_json::from_value(data.get("clients").cloned().unwrap_or_default())?;
        let quotes: Vec<Quote> =
            serde_json::from_value(data.get("quotes").cloned().unwrap_or_default())?;
        let invoices: Vec<Invoice> =
            serde_json::from_value(data.get("invoices").cloned().unwrap_or_default())?;
        let settings: Settings = serde_json::from_value(
            data.get("settings")
                .cloned()
                .unwrap_or(serde_json::Value::Null),
        )
        .unwrap_or_default();
        let users: Vec<crate::models::User> =
            serde_json::from_value(data.get("users").cloned().unwrap_or_default())?;
        // Clear existing data
        self.profiles.clear()?;
        self.clients.clear()?;
        self.quotes.clear()?;
        self.invoices.clear()?;
        self.users.clear()?;
        // Insert
        for p in profiles {
            self.upsert_profile(&p)?;
        }
        for c in clients {
            self.upsert_client(&c)?;
        }
        for q in quotes {
            self.upsert_quote(&q)?;
        }
        for i in invoices {
            self.upsert_invoice(&i)?;
        }
        for u in users {
            self.upsert_user(&u)?;
        }
        self.save_settings(&settings)?;
        Ok(())
    }

    /// Insert or update a user.  Usernames must be unique; inserting
    /// a user with an existing username will overwrite the existing
    /// record.
    pub fn upsert_user(&self, user: &crate::models::User) -> Result<(), DbError> {
        let key = user.username.clone();
        let bytes = Self::serialize(user)?;
        self.users.insert(key.as_bytes(), bytes)?;
        Ok(())
    }

    /// Get a user by username.  Returns NotFound if none exists.
    pub fn get_user_by_username(&self, username: &str) -> Result<crate::models::User, DbError> {
        let bytes = self.users.get(username.as_bytes())?;
        let user: crate::models::User = Self::deserialize(bytes)?;
        Ok(user)
    }

    /// List all users.  Intended for exporting; not exposed via API.
    pub fn list_users(&self) -> Result<Vec<crate::models::User>, DbError> {
        let mut users = Vec::new();
        for res in self.users.iter().values() {
            let val = res?;
            let user: crate::models::User = serde_json::from_slice(&val)?;
            users.push(user);
        }
        Ok(users)
    }

    // ---------- Files ---------- -start
    // ---------- Files ---------- -start
    // ---------- Files ---------- -start

    // ---------------------------------------------------------------------
    // File management operations
    //
    /// Insert or update a file entry.  The caller must ensure that the
    /// file is already saved on disk at `file.path`.  If an entry with
    /// the same id exists it will be overwritten.
    pub fn upsert_file(&self, file: &FileEntry) -> Result<(), DbError> {
        let key = file.id.to_string();
        let bytes = Self::serialize(file)?;
        self.files.insert(key, bytes)?;
        Ok(())
    }

    /// Get a file entry by id.
    pub fn get_file(&self, id: &Uuid) -> Result<FileEntry, DbError> {
        let bytes = self.files.get(id.to_string())?;
        let entry: FileEntry = Self::deserialize(bytes)?;
        Ok(entry)
    }

    /// Delete a file entry and return it.  Note: the physical file on
    /// disk must be removed separately by the caller.
    pub fn delete_file(&self, id: &Uuid) -> Result<FileEntry, DbError> {
        let bytes = self.files.remove(id.to_string())?;
        let entry: FileEntry = Self::deserialize(bytes)?;
        Ok(entry)
    }

    /// List files optionally filtered by folder name.  Passing None
    /// returns all files across all folders.  Results are not sorted.
    pub fn list_files(&self, folder: Option<&str>) -> Result<Vec<FileEntry>, DbError> {
        let mut files = Vec::new();
        for res in self.files.iter().values() {
            let val = res?;
            let entry: FileEntry = serde_json::from_slice(&val)?;
            if let Some(f) = folder {
                if let Some(ref entry_folder) = entry.folder {
                    if entry_folder == f {
                        files.push(entry);
                    }
                }
            } else {
                files.push(entry);
            }
        }
        Ok(files)
    }

    /// List distinct folder names stored in the database.  Entries
    /// without a folder (None) are not included.  The returned list
    /// is not sorted.
    pub fn list_folders(&self) -> Result<Vec<String>, DbError> {
        let mut folders = std::collections::HashSet::new();
        for res in self.files.iter().values() {
            let val = res?;
            let entry: FileEntry = serde_json::from_slice(&val)?;
            if let Some(folder) = entry.folder.clone() {
                folders.insert(folder);
            }
        }
        Ok(folders.into_iter().collect())
    }
    // store an explicit empty-folder marker so empty folders show up
    // pub fn create_folder(&self, name: &str) -> Result<(), DbError> {
    //     self.settings.insert(format!("folder::{name}"), b"1")?; // reuse settings tree as a kv bucket
    //     Ok(())
    // }
        // store explicit marker “folder::<name>”
        pub fn create_folder(&self, name: &str) -> Result<(), DbError> {
            self.settings.insert(format!("folder::{}", name), b"1")?;
            Ok(())
        }
          // settings tree holds markers
          pub fn create_folder_for_owner(&self, owner: &str, name: &str) -> Result<(), DbError> {
            let key = format!("folder::{owner}::{name}");
            if self.settings.contains_key(&key)? { return Err(DbError::AlreadyExists); }
            self.settings.insert(key, b"1")?;
            Ok(())
        }

    // pub fn list_folders(&self) -> Result<Vec<String>, DbError> {
    //     let mut out = Vec::new();
    //     for kv in self.settings.scan_prefix("folder::") {
    //         let (k, _v) = kv?;
    //         let key = String::from_utf8(k.to_vec()).unwrap_or_default();
    //         if let Some(name) = key.strip_prefix("folder::") { out.push(name.to_string()); }
    //     }
    //     out.sort();
    //     out.dedup();
    //     Ok(out)
    // }

 // union: explicit markers + folders seen in files
    pub fn list_all_folders(&self) -> Result<Vec<String>, DbError> {
        use std::collections::BTreeSet;
        let mut set: BTreeSet<String> = BTreeSet::new();

        // 1) explicit markers
        for kv in self.settings.scan_prefix("folder::") {
            let (k, _v) = kv?;
            let key = String::from_utf8(k.to_vec()).unwrap_or_default();
            if let Some(name) = key.strip_prefix("folder::") {
                set.insert(name.to_string());
            }
        }

        // 2) folders inferred from files
        for kv in self.files.iter() {
            let (_k, v) = kv?;
            let f: crate::models::FileEntry = serde_json::from_slice(&v)?;
            if let Some(folder) = &f.folder {
                if !folder.is_empty() {
                    set.insert(folder.clone());
                    // also ensure parents exist: “A/B/C” => “A”, “A/B”
                    let parts: Vec<&str> = folder.split('/').collect();
                    for i in 1..parts.len() {
                        set.insert(parts[..i].join("/"));
                    }
                }
            }
        }

        Ok(set.into_iter().collect())
    }
    pub fn list_folders_for_owner(&self, owner: &str) -> Result<Vec<String>, DbError> {
        let prefix = format!("folder::{owner}::");
        let mut out: Vec<String> = Vec::new();

        // explicit markers
        for kv in self.settings.scan_prefix(prefix.as_bytes()) {
            let (k, _v) = kv?;
            let key = String::from_utf8(k.to_vec()).unwrap_or_default();
            if let Some(name) = key.splitn(3, "::").nth(2) {
                out.push(name.to_string());
                // ensure parent chain exists in listing
                let parts: Vec<&str> = name.split('/').collect();
                for i in 1..parts.len() {
                    out.push(parts[..i].join("/"));
                }
            }
        }

        out.sort();
        out.dedup();
        Ok(out)
    }
    // ---------- sharing ----------
    // store reverse map: user_share::<member>::<owner>::<folder> -> "1"
    pub fn share_folder_with(&self, owner: &str, name: &str, member: &str) -> Result<(), DbError> {
        let exists = self.settings.contains_key(format!("folder::{owner}::{name}"))?;
        if !exists { return Err(DbError::NotFound); }
        let key = format!("user_share::{member}::{owner}::{name}");
        self.shares.insert(key, b"1")?;
        Ok(())
    }

    /// Folders shared *to* member: Vec<(owner, folder)>
    pub fn list_folders_shared_with(&self, member: &str) -> Result<Vec<(String,String)>, DbError> {
        let prefix = format!("user_share::{member}::");
        let mut out = Vec::new();
        for kv in self.shares.scan_prefix(prefix.as_bytes()) {
            let (k, _v) = kv?;
            let s = String::from_utf8(k.to_vec()).unwrap_or_default();
            // user_share::<member>::<owner>::<folder>
            if let Some(rest) = s.strip_prefix(&prefix) {
                if let Some((own, folder)) = rest.split_once("::") {
                    out.push((own.to_string(), folder.to_string()));
                }
            }
        }
        Ok(out)
    }
    // Update FileEntry.folder and move file on disk if you encode folder in the path.
    pub fn move_files(&self, ids: &[Uuid], target: &str) -> Result<(), DbError> {
        for id in ids {
            let mut f = self.get_file(id)?;
            // if your path encodes folder, move the file on disk here
            // std::fs::create_dir_all(target_dir)?;
            // std::fs::rename(&f.path, &new_path)?;
            f.folder = Some(target.to_string());
            self.upsert_file(&f)?;
        }
        self.create_folder(target).ok(); // ensure target exists
        Ok(())
    }

    pub fn copy_files(&self, ids: &[Uuid], target: &str) -> Result<(), DbError> {
        for id in ids {
            let f = self.get_file(id)?;
            let mut copy = f.clone();
            copy.id = Uuid::new_v4();
            copy.folder = Some(target.to_string());
            // std::fs::copy(&f.path, &new_path)?;
            self.upsert_file(&copy)?;
        }
        self.create_folder(target).ok();
        Ok(())
    }

     // ---------- Files ---------- -end
     // ---------- Files ---------- -end
     // ---------- Files ---------- -end

}
