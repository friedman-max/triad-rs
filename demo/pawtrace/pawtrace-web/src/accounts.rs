//! Shopper and staff credentials, and the server-side sessions the cookies point at.
//!
//! Passwords are Argon2id hashes in this process (a side store, not the event log). The demo
//! uses a low memory cost so startup stays quick; a production deployment raises it to the
//! OWASP minimum. Seeded passwords are fake and are written up in the Pawtrace README.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::http::HeaderMap;

use crate::session::{self, valid_token};

/// One seeded staff account. The password is a demo value, not a production secret.
pub struct DemoStaff {
    /// Stream id.
    pub id: &'static str,
    /// Name on the audit trail.
    pub name: &'static str,
    /// Login email.
    pub email: &'static str,
    /// Role.
    pub role: &'static str,
    /// Password. Fake, and documented in the README.
    pub password: &'static str,
}

/// Back-office accounts created at startup.
pub const DEMO_STAFF: [DemoStaff; 3] = [
    DemoStaff {
        id: "staff_sam",
        name: "Sam Rivera",
        email: "sam@pawtrace.demo",
        role: "admin",
        password: "demo-admin",
    },
    DemoStaff {
        id: "staff_riley",
        name: "Riley Chen",
        email: "riley@pawtrace.demo",
        role: "ops",
        password: "demo-ops",
    },
    DemoStaff {
        id: "staff_jules",
        name: "Jules Park",
        email: "jules@pawtrace.demo",
        role: "support",
        password: "demo-support",
    },
];

/// A shopper account seeded next to the month of history. Password `demo-shopper`.
pub const DEMO_CUSTOMER_EMAIL: &str = "maya@pawtrace.demo";
/// Fake password for [`DEMO_CUSTOMER_EMAIL`].
pub const DEMO_CUSTOMER_PASSWORD: &str = "demo-shopper";
/// Maya's customer id in the seed.
pub const DEMO_CUSTOMER_ID: &str = "cus_maya";
/// Maya's account cart. A guest cart is merged into this on login.
pub const DEMO_CUSTOMER_CART: &str = "cart_maya";

struct ShopSession {
    customer_id: String,
    cart_id: String,
    account: bool,
    name: String,
}

struct AdminSession {
    staff_id: String,
    name: String,
    email: String,
    role: String,
}

struct CustomerCred {
    customer_id: String,
    cart_id: String,
    email: String,
    name: String,
    password_hash: String,
}

struct StaffCred {
    staff_id: String,
    name: String,
    email: String,
    role: String,
    password_hash: String,
}

struct Inner {
    shop: HashMap<String, ShopSession>,
    admin: HashMap<String, AdminSession>,
    customers: HashMap<String, CustomerCred>,
    staff: HashMap<String, StaffCred>,
}

/// The process-wide credential and session store.
pub struct Accounts {
    inner: Mutex<Inner>,
}

impl Accounts {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                shop: HashMap::new(),
                admin: HashMap::new(),
                customers: HashMap::new(),
                staff: HashMap::new(),
            }),
        }
    }

    /// The one store for this process.
    pub fn shared() -> &'static Accounts {
        static ACCOUNTS: OnceLock<Accounts> = OnceLock::new();
        ACCOUNTS.get_or_init(Accounts::new)
    }

    /// Stores the seeded hashes. Safe to call more than once.
    pub fn seed_demo_credentials(&self) {
        let mut inner = self.inner.lock().expect("accounts");
        if inner.staff.contains_key(DEMO_STAFF[0].email) {
            return;
        }
        for staff in DEMO_STAFF {
            inner.staff.insert(
                staff.email.to_owned(),
                StaffCred {
                    staff_id: staff.id.to_owned(),
                    name: staff.name.to_owned(),
                    email: staff.email.to_owned(),
                    role: staff.role.to_owned(),
                    password_hash: hash_password(staff.password),
                },
            );
        }
        inner.customers.insert(
            DEMO_CUSTOMER_EMAIL.to_owned(),
            CustomerCred {
                customer_id: DEMO_CUSTOMER_ID.to_owned(),
                cart_id: DEMO_CUSTOMER_CART.to_owned(),
                email: DEMO_CUSTOMER_EMAIL.to_owned(),
                name: "Maya Chen".to_owned(),
                password_hash: hash_password(DEMO_CUSTOMER_PASSWORD),
            },
        );
    }

    /// The shop session for a cookie, remembering a guest the first time their token is seen.
    pub fn shop(&self, token: &str) -> Option<ShopView> {
        if !valid_token(token) {
            return None;
        }
        let mut inner = self.inner.lock().expect("accounts");
        if let Some(session) = inner.shop.get(token) {
            return Some(ShopView::from(session));
        }
        let session = ShopSession {
            customer_id: format!("cus_{token}"),
            cart_id: format!("cart_{token}"),
            account: false,
            name: String::new(),
        };
        let view = ShopView::from(&session);
        inner.shop.insert(token.to_owned(), session);
        Some(view)
    }

    /// The staff session for a cookie.
    pub fn admin(&self, token: &str) -> Option<AdminView> {
        self.inner
            .lock()
            .expect("accounts")
            .admin
            .get(token)
            .map(AdminView::from)
    }

    /// Creates an account on the current guest ids. The password is hashed and not returned.
    pub fn sign_up(
        &self,
        token: &str,
        name: &str,
        email: &str,
        password: &str,
    ) -> Result<ShopView, String> {
        let email = email.trim().to_ascii_lowercase();
        if password.len() < 8 {
            return Err("Use at least 8 characters.".into());
        }
        let mut inner = self.inner.lock().expect("accounts");
        if inner.customers.contains_key(&email) {
            return Err("An account with that email already exists. Log in instead.".into());
        }
        let Some(current) = inner.shop.get(token) else {
            return Err("Your session expired. Reload the page and try again.".into());
        };
        let view = ShopView {
            customer_id: current.customer_id.clone(),
            cart_id: current.cart_id.clone(),
            account: true,
            name: name.trim().to_owned(),
            email: email.clone(),
        };
        inner.customers.insert(
            email.clone(),
            CustomerCred {
                customer_id: view.customer_id.clone(),
                cart_id: view.cart_id.clone(),
                email,
                name: view.name.clone(),
                password_hash: hash_password(password),
            },
        );
        if let Some(session) = inner.shop.get_mut(token) {
            session.account = true;
            session.name.clone_from(&view.name);
        }
        Ok(view)
    }

    /// Checks the password and returns the account's ids. Does not rotate the cookie; the
    /// caller does, after merging carts.
    pub fn check_customer(&self, email: &str, password: &str) -> Result<ShopView, String> {
        let email = email.trim().to_ascii_lowercase();
        let inner = self.inner.lock().expect("accounts");
        let Some(cred) = inner.customers.get(&email) else {
            return Err("That email and password do not match.".into());
        };
        if !verify_password(password, &cred.password_hash) {
            return Err("That email and password do not match.".into());
        }
        Ok(ShopView {
            customer_id: cred.customer_id.clone(),
            cart_id: cred.cart_id.clone(),
            account: true,
            name: cred.name.clone(),
            email: cred.email.clone(),
        })
    }

    /// Checks a staff password.
    pub fn check_staff(&self, email: &str, password: &str) -> Result<AdminView, String> {
        let email = email.trim().to_ascii_lowercase();
        let inner = self.inner.lock().expect("accounts");
        let Some(cred) = inner.staff.get(&email) else {
            return Err("That email and password do not match.".into());
        };
        if !verify_password(password, &cred.password_hash) {
            return Err("That email and password do not match.".into());
        }
        Ok(AdminView {
            staff_id: cred.staff_id.clone(),
            name: cred.name.clone(),
            email: cred.email.clone(),
            role: cred.role.clone(),
        })
    }

    /// Updates the role cached for future logins. Open sessions keep the old role until
    /// the next login; the event log is the audit of the change.
    pub fn set_staff_role(&self, email: &str, role: &str) {
        if let Some(cred) = self
            .inner
            .lock()
            .expect("accounts")
            .staff
            .get_mut(&email.to_ascii_lowercase())
        {
            cred.role = role.to_owned();
        }
    }

    /// Replaces a shop cookie with a new token bound to `view`. The old token stops working.
    pub fn rotate_shop(&self, old: &str, view: &ShopView) -> String {
        let token = fresh_token();
        let mut inner = self.inner.lock().expect("accounts");
        inner.shop.remove(old);
        inner.shop.insert(
            token.clone(),
            ShopSession {
                customer_id: view.customer_id.clone(),
                cart_id: view.cart_id.clone(),
                account: view.account,
                name: view.name.clone(),
            },
        );
        token
    }

    /// Opens a staff session and returns its cookie token.
    pub fn open_admin(&self, view: &AdminView) -> String {
        let token = fresh_token();
        self.inner.lock().expect("accounts").admin.insert(
            token.clone(),
            AdminSession {
                staff_id: view.staff_id.clone(),
                name: view.name.clone(),
                email: view.email.clone(),
                role: view.role.clone(),
            },
        );
        token
    }

    /// Forgets a shop cookie.
    pub fn close_shop(&self, token: &str) {
        self.inner.lock().expect("accounts").shop.remove(token);
    }

    /// Forgets a staff cookie.
    pub fn close_admin(&self, token: &str) {
        self.inner.lock().expect("accounts").admin.remove(token);
    }
}

/// A shop session the pages can render.
#[derive(Clone, Debug)]
pub struct ShopView {
    /// Customer id.
    pub customer_id: String,
    /// Cart id.
    pub cart_id: String,
    /// Signed in, not a guest.
    pub account: bool,
    /// Name, empty for a guest.
    pub name: String,
    /// Email, empty for a guest.
    pub email: String,
}

impl ShopView {
    fn from(session: &ShopSession) -> Self {
        Self {
            customer_id: session.customer_id.clone(),
            cart_id: session.cart_id.clone(),
            account: session.account,
            name: session.name.clone(),
            email: String::new(),
        }
    }
}

/// A staff session.
#[derive(Clone, Debug)]
pub struct AdminView {
    /// Staff id.
    pub staff_id: String,
    /// Name.
    pub name: String,
    /// Email.
    pub email: String,
    /// `admin`, `ops` or `support`.
    pub role: String,
}

impl AdminView {
    fn from(session: &AdminSession) -> Self {
        Self {
            staff_id: session.staff_id.clone(),
            name: session.name.clone(),
            email: session.email.clone(),
            role: session.role.clone(),
        }
    }
}

/// `Set-Cookie` for a shop or staff session. `Secure` when the request arrived over HTTPS.
pub fn set_cookie(headers: &HeaderMap, name: &str, token: &str) -> String {
    let secure = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("https"));
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}={token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax{secure}")
}

/// Clears a cookie.
pub fn clear_cookie(name: &str) -> String {
    format!("{name}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax")
}

fn fresh_token() -> String {
    uuid::Uuid::now_v7().simple().to_string()
}

fn hasher() -> Argon2<'static> {
    // 8 MiB, one iteration: a demo cost, not the OWASP production minimum (19 MiB, two iterations).
    let params = Params::new(8 * 1024, 1, 1, None).expect("argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    hasher()
        .hash_password(password.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn verify_password(password: &str, encoded: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(encoded) else {
        return false;
    };
    hasher()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Hires the seeded staff and registers Maya, ignoring "already hired".
pub async fn ensure_staff<S: triad_runtime::Store + 'static>(
    runtime: &triad_http::Shared<S>,
) -> Result<(), String> {
    use pawtrace::customer::{Customer, CustomerCommand, Register};
    use pawtrace::staff::{Hire, Staff, StaffCommand};
    use triad_core::Ctx;
    for staff in DEMO_STAFF {
        let mut ctx = Ctx::new(crate::driver::now_ms());
        ctx.actor = Some("seed".into());
        ctx.tenant = Some("admin".into());
        let command = StaffCommand::Hire(Hire {
            name: staff.name.into(),
            email: staff.email.into(),
            role: staff.role.into(),
        });
        let _ = runtime
            .execute::<Staff>(&staff.id.to_owned(), &command, &ctx)
            .await;
    }
    let mut ctx = Ctx::new(crate::driver::now_ms());
    ctx.actor = Some(DEMO_CUSTOMER_ID.into());
    let command = CustomerCommand::Register(Register {
        name: "Maya Chen".into(),
        email: DEMO_CUSTOMER_EMAIL.into(),
    });
    let _ = runtime
        .execute::<Customer>(&DEMO_CUSTOMER_ID.to_owned(), &command, &ctx)
        .await;
    Ok(())
}

/// Cookie name re-export so callers do not reach into the session module for both.
pub fn shop_cookie(headers: &HeaderMap) -> Option<&str> {
    session::cookie(headers, session::COOKIE_NAME).filter(|token| valid_token(token))
}

/// Staff cookie.
pub fn admin_cookie(headers: &HeaderMap) -> Option<&str> {
    session::cookie(headers, session::ADMIN_COOKIE).filter(|token| valid_token(token))
}
