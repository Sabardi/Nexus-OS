//! Signing in, with an optional second step.

use nexus_core::{
    auth::User,
    mfa,
    secrets::{SecretStore, Sensitive},
    Error, ErrorKind, Result,
};

use super::App;

fn pending_id(user_id: &str) -> String {
    format!("mfa-pending-{user_id}")
}

fn unix_time() -> i64 {
    chrono::Utc::now().timestamp()
}

impl App {
    /// Check everything and open a session. Returns the session token.
    pub fn sign_in(&self, username: &str, password: &Sensitive, code: Option<&str>) -> Result<String> {
        let user = self.accounts.check_credentials(username, password)?;
        if user.mfa_enabled {
            let code = code.map(str::trim).filter(|code| !code.is_empty());
            let code = code.ok_or_else(|| {
                Error::new(ErrorKind::MfaRequired, "enter the code from your authenticator app or a recovery code")
            })?;
            if !self.check_code(&user, code)? {
                // Counts towards the lockout, so codes cannot be guessed.
                self.accounts.record_failure(&user.id)?;
                return Err(Error::new(ErrorKind::Unauthorized, "the code is wrong or was already used"));
            }
        }
        self.accounts.complete_login(&user.id)
    }

    fn check_code(&self, user: &User, code: &str) -> Result<bool> {
        let digits: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let secret = self
            .secrets
            .get(&SecretStore::mfa_id(&user.id))?
            .ok_or_else(|| Error::internal("the two-step secret is missing"))?;
        match mfa::matching_step(secret.expose(), &digits, unix_time()) {
            Some(step) => self.accounts.use_mfa_step(&user.id, step),
            None => self.accounts.use_recovery_code(&user.id, &code.to_ascii_uppercase()),
        }
    }

    /// Prepare the second step. It is not active before [`App::enable_mfa`].
    pub fn start_mfa(&self, user: &User) -> Result<String> {
        if user.mfa_enabled {
            return Err(Error::conflict("two-step sign-in is already on"));
        }
        let secret = mfa::new_secret();
        self.secrets.put_as(&pending_id(&user.id), &Sensitive::new(secret.as_str()))?;
        Ok(secret)
    }

    /// Switch it on after a correct code. Returns the recovery codes, once.
    pub fn enable_mfa(&self, user: &User, code: &str) -> Result<Vec<String>> {
        let pending = pending_id(&user.id);
        let secret =
            self.secrets.get(&pending)?.ok_or_else(|| Error::conflict("start again and scan the new QR code"))?;
        let step = mfa::matching_step(secret.expose(), code.trim(), unix_time())
            .ok_or_else(|| Error::invalid("the code is wrong; check that the clock of your phone is correct"))?;
        let codes = mfa::new_recovery_codes();
        self.secrets.put_as(&SecretStore::mfa_id(&user.id), &secret)?;
        self.accounts.enable_mfa(&user.id, step, &codes)?;
        self.secrets.delete(&pending)?;
        Ok(codes)
    }
}
