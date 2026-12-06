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
    pub(crate) fn new() -> Self {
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

    /// Stores the seeded hashes and demo roles. A second call does nothing, so a role
    /// already taken from the log is left as it is.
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
    ///
    /// The role comes from the credential, not a copy taken at login, so a role change is
    /// visible on the next request.
    pub fn admin(&self, token: &str) -> Option<AdminView> {
        let mut inner = self.inner.lock().expect("accounts");
        let staff_id = inner.admin.get(token)?.staff_id.clone();
        let role = inner
            .staff
            .values()
            .find(|cred| cred.staff_id == staff_id)
            .map(|cred| cred.role.clone())?;
        pawtrace::access::Role::parse(&role)?;
        let session = inner.admin.get_mut(token)?;
        session.role = role;
        Some(AdminView::from(session))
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
        // Copy the hash and drop the lock before Argon2. `shop` and `admin` take the same
        // lock on every request, so a verify must not hold it.
        let stored = {
            let inner = self.inner.lock().expect("accounts");
            inner
                .customers
                .get(&email)
                .map(|cred| cred.password_hash.clone())
        };
        if !password_matches(stored.as_deref(), password) {
            return Err("That email and password do not match.".into());
        }
        let inner = self.inner.lock().expect("accounts");
        let Some(cred) = inner.customers.get(&email) else {
            return Err("That email and password do not match.".into());
        };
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
        let stored = {
            let inner = self.inner.lock().expect("accounts");
            inner
                .staff
                .get(&email)
                .map(|cred| cred.password_hash.clone())
        };
        if !password_matches(stored.as_deref(), password) {
            return Err("That email and password do not match.".into());
        }
        let inner = self.inner.lock().expect("accounts");
        let Some(cred) = inner.staff.get(&email) else {
            return Err("That email and password do not match.".into());
        };
        Ok(AdminView {
            staff_id: cred.staff_id.clone(),
            name: cred.name.clone(),
            email: cred.email.clone(),
            role: cred.role.clone(),
        })
    }

    /// Updates the role on the credential and on every open session for that person.
    ///
    /// The next request sees the new role without a new login. An unknown role drops those
    /// sessions instead of leaving the previous role in place.
    pub fn set_staff_role(&self, email: &str, role: &str) {
        let email = email.trim().to_ascii_lowercase();
        let mut inner = self.inner.lock().expect("accounts");
        let Some(staff_id) = inner.staff.get(&email).map(|cred| cred.staff_id.clone()) else {
            return;
        };
        apply_role(&mut inner, &staff_id, &email, role);
    }

    /// [`set_staff_role`](Self::set_staff_role) looked up by staff id (the stream id).
    pub fn set_staff_role_by_id(&self, staff_id: &str, role: &str) {
        let mut inner = self.inner.lock().expect("accounts");
        let Some(email) = inner
            .staff
            .values()
            .find(|cred| cred.staff_id == staff_id)
            .map(|cred| cred.email.clone())
        else {
            inner
                .admin
                .retain(|_, session| session.staff_id != staff_id);
            return;
        };
        apply_role(&mut inner, staff_id, &email, role);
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

/// `Set-Cookie` for a shop or staff session.
///
/// `Secure` when the session middleware marked the request HTTPS. On this server that mark
/// comes from `PAWTRACE_TRUST_PROXY=1` and `x-forwarded-proto: https`. A client-supplied
/// header on its own does not turn the flag on, so local `http://127.0.0.1` still works.
pub fn set_cookie(headers: &HeaderMap, name: &str, token: &str) -> String {
    cookie_value(name, token, session::https_marked(headers))
}

/// The cookie string `stamp` and [`set_cookie`] both write.
#[must_use]
pub fn cookie_value(name: &str, token: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}={token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax{secure}")
}

/// Clears a cookie. `Secure` matches the request, so a `Secure` cookie is actually cleared.
pub fn clear_cookie(headers: &HeaderMap, name: &str) -> String {
    let secure = if session::https_marked(headers) {
        "; Secure"
    } else {
        ""
    };
    format!("{name}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax{secure}")
}

fn apply_role(inner: &mut Inner, staff_id: &str, email: &str, role: &str) {
    if pawtrace::access::Role::parse(role).is_none() {
        inner
            .admin
            .retain(|_, session| session.staff_id != staff_id);
        return;
    }
    if let Some(cred) = inner.staff.get_mut(email) {
        cred.role = role.to_owned();
    }
    for session in inner.admin.values_mut() {
        if session.staff_id == staff_id {
            session.role = role.to_owned();
        }
    }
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

/// A stored hash, or a dummy hash when the account does not exist, so the two cases take
/// the same time. The dummy is not a credential anyone can log in with.
fn password_matches(stored: Option<&str>, password: &str) -> bool {
    verify_password(password, stored.unwrap_or_else(|| dummy_hash()))
}

fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password("not-a-pawtrace-account"))
        .as_str()
}

/// Copies each seeded staff member's role off the `Staff` aggregate onto `accounts`.
///
/// Call this after [`Accounts::seed_demo_credentials`]. The seed writes the demo role into
/// an empty map; this replaces it when the log already has a different one, and leaves the
/// demo role when the person has not been hired yet.
///
/// # Errors
/// The store could not load a staff stream.
pub async fn restore_staff_roles<S: triad_runtime::Store + 'static>(
    accounts: &Accounts,
    runtime: &triad_http::Shared<S>,
) -> Result<(), String> {
    use pawtrace::staff::Staff;
    for staff in DEMO_STAFF {
        let loaded = runtime
            .load::<Staff>(&staff.id.to_owned())
            .await
            .map_err(|error| error.to_string())?;
        if loaded.state.active {
            accounts.set_staff_role_by_id(staff.id, &loaded.state.role);
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_change_refreshes_the_open_session() {
        let accounts = Accounts::new();
        accounts.seed_demo_credentials();
        let jules = accounts
            .check_staff("jules@pawtrace.demo", DEMO_STAFF[2].password)
            .expect("seeded support login");
        let token = accounts.open_admin(&jules);
        assert_eq!(accounts.admin(&token).expect("session").role, "support");

        accounts.set_staff_role("jules@pawtrace.demo", "ops");
        assert_eq!(
            accounts.admin(&token).expect("still signed in").role,
            "ops",
            "the next request uses the new role"
        );

        accounts.set_staff_role_by_id("staff_jules", "admin");
        assert_eq!(
            accounts.admin(&token).expect("still signed in").role,
            "admin"
        );

        accounts.set_staff_role("jules@pawtrace.demo", "owner");
        assert!(
            accounts.admin(&token).is_none(),
            "an unknown role ends the session instead of keeping admin"
        );
    }

    #[tokio::test]
    async fn a_restart_keeps_a_demotion_the_process_checkpoint_already_passed() {
        use std::sync::Arc;

        use pawtrace::staff::{ChangeRole, Staff, StaffCommand};
        use triad_core::Ctx;
        use triad_runtime::{MemoryStore, Runtime, Store};

        let store = Arc::new(MemoryStore::new());
        let runtime = Arc::new(Runtime::new(&pawtrace::app(), Arc::clone(&store)));
        ensure_staff(&runtime).await.expect("hire");
        let mut ctx = Ctx::new(1);
        ctx.actor = Some("Sam Rivera".into());
        ctx.tenant = Some("admin".into());
        runtime
            .execute::<Staff>(
                &"staff_sam".to_owned(),
                &StaffCommand::ChangeRole(ChangeRole {
                    role: "support".into(),
                }),
                &ctx,
            )
            .await
            .expect("demote");
        let head = store
            .read_all(0, 100)
            .await
            .expect("log")
            .last()
            .expect("events")
            .position;
        store
            .write_checkpoint(crate::driver::CHECKPOINT, head)
            .await
            .expect("checkpoint");
        let processes = pawtrace::processes::all();
        let read = crate::driver::step(&runtime, &processes, &|| 1)
            .await
            .expect("step");
        assert_eq!(
            read, 0,
            "the process checkpoint is already past RoleChanged"
        );

        let restarted = Accounts::new();
        restarted.seed_demo_credentials();
        assert_eq!(
            restarted
                .check_staff("sam@pawtrace.demo", "demo-admin")
                .expect("seed login")
                .role,
            "admin"
        );
        let mut watch = crate::driver::StaffRoleWatch::default();
        let applied = crate::driver::sync_staff_roles(&runtime, &restarted, &mut watch)
            .await
            .expect("scan from the start of the log");
        assert!(applied >= 1, "RoleChanged is not skipped");
        assert_eq!(
            restarted
                .check_staff("sam@pawtrace.demo", "demo-admin")
                .expect("login")
                .role,
            "support"
        );
        // Seeding again must not put the demo admin role back over the log.
        restarted.seed_demo_credentials();
        restore_staff_roles(&restarted, &runtime)
            .await
            .expect("restore");
        assert_eq!(
            restarted
                .check_staff("sam@pawtrace.demo", "demo-admin")
                .expect("login after restore")
                .role,
            "support"
        );
    }

    #[test]
    fn a_missing_email_is_not_faster_than_a_wrong_password() {
        let accounts = Accounts::new();
        accounts.seed_demo_credentials();
        let _ = dummy_hash();
        let missing = std::time::Instant::now();
        let missing_err = accounts
            .check_customer("nobody@example.com", "not-the-password")
            .expect_err("no such account");
        let missing = missing.elapsed();
        let wrong = std::time::Instant::now();
        let wrong_err = accounts
            .check_customer(DEMO_CUSTOMER_EMAIL, "not-the-password")
            .expect_err("wrong password");
        let wrong = wrong.elapsed();
        assert_eq!(missing_err, wrong_err);
        assert!(
            missing.as_micros() * 4 > wrong.as_micros(),
            "missing email {missing:?} was much faster than a wrong password {wrong:?}"
        );
    }

    #[test]
    fn the_cookie_writer_sets_secure_from_the_https_mark_only() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let plain = set_cookie(&headers, "pt_session", "abc123");
        assert!(!plain.contains("Secure"), "{plain}");
        headers.insert(session::HTTPS_MARK, "1".parse().unwrap());
        let secure = set_cookie(&headers, "pt_session", "abc123");
        assert!(secure.contains("Secure"), "{secure}");
        assert_eq!(
            cookie_value("pt_session", "abc123", true),
            secure,
            "stamp and login share one writer"
        );
    }
}
