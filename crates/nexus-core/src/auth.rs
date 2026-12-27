//! Local accounts and sessions.

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{Duration, Utc};
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    config::SecurityConfig,
    db::Db,
    new_id, now,
    rbac::{Permission, Role},
    secrets::{random_token, SecretStore, Sensitive},
    to_timestamp, Error, ErrorKind, Result,
};

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub role: Role,
    pub disabled: bool,
    pub created_at: String,
    pub last_login_at: Option<String>,
    pub mfa_enabled: bool,
    /// Sees only the environments in `environments`. Ignored for administrators.
    pub restricted: bool,
    pub environments: Vec<String>,
}

const USER_COLUMNS: &str = "id, username, role, disabled, created_at, last_login_at, mfa_enabled, restricted,
    (SELECT group_concat(environment_id) FROM environment_access WHERE user_id = users.id)";

fn read_user(row: &Row) -> rusqlite::Result<User> {
    let role: String = row.get(2)?;
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        role: Role::parse(&role).unwrap_or(Role::Viewer),
        disabled: row.get(3)?,
        created_at: row.get(4)?,
        last_login_at: row.get(5)?,
        mfa_enabled: row.get(6)?,
        restricted: row.get(7)?,
        environments: row
            .get::<_, Option<String>>(8)?
            .map(|ids| ids.split(',').map(str::to_owned).collect())
            .unwrap_or_default(),
    })
}

impl User {
    /// Whether this person may only use the environments shared with them.
    pub fn is_restricted(&self) -> bool {
        self.restricted && self.role < Role::Administrator
    }

    pub fn allows(&self, permission: Permission) -> bool {
        // Network details belong to the whole computer, not to one environment.
        self.role.allows(permission) && !(self.is_restricted() && permission == Permission::InspectNetwork)
    }

    pub fn permissions(&self) -> Vec<Permission> {
        Permission::ALL.into_iter().filter(|permission| self.allows(*permission)).collect()
    }

    pub fn sees_environment(&self, id: &str) -> bool {
        !self.is_restricted() || self.environments.iter().any(|shared| shared == id)
    }
}

pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token))
}

fn hash_password(password: &Sensitive) -> Result<String> {
    let length = password.expose().chars().count();
    if !(10..=256).contains(&length) {
        return Err(Error::invalid("the password must have 10 to 256 characters"));
    }
    Argon2::default()
        .hash_password(password.expose().as_bytes(), &SaltString::generate(&mut OsRng))
        .map(|hash| hash.to_string())
        .map_err(|_| Error::internal("could not hash the password"))
}

fn verify_password(password: &Sensitive, hash: &str) -> bool {
    PasswordHash::new(hash)
        .is_ok_and(|parsed| Argon2::default().verify_password(password.expose().as_bytes(), &parsed).is_ok())
}

fn validate_username(username: &str) -> Result<()> {
    let ok =
        (3..=32).contains(&username.len()) && username.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    ok.then_some(())
        .ok_or_else(|| Error::invalid("the username must have 3 to 32 letters, digits, dots, dashes or underscores"))
}

#[derive(Clone)]
pub struct Accounts {
    db: Db,
    policy: SecurityConfig,
}

impl Accounts {
    pub fn new(db: Db, policy: SecurityConfig) -> Self {
        Self { db, policy }
    }

    pub fn has_users(&self) -> Result<bool> {
        Ok(self.db.lock().query_row("SELECT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))?)
    }

    pub fn create(&self, username: &str, password: &Sensitive, role: Role) -> Result<User> {
        validate_username(username)?;
        let hash = hash_password(password)?;
        let id = new_id();
        self.db.lock().execute(
            "INSERT INTO users (id, username, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, username, hash, role.as_str(), now()],
        )?;
        self.get(&id)
    }

    /// Create the first account. Atomic, so two racing requests cannot both win.
    pub fn create_first_owner(&self, username: &str, password: &Sensitive) -> Result<User> {
        validate_username(username)?;
        let hash = hash_password(password)?;
        let id = new_id();
        let inserted = self.db.lock().execute(
            "INSERT INTO users (id, username, password_hash, role, created_at, last_login_at)
             SELECT ?1, ?2, ?3, 'owner', ?4, ?4 WHERE NOT EXISTS (SELECT 1 FROM users)",
            params![id, username, hash, now()],
        )?;
        if inserted == 0 {
            return Err(Error::conflict("the first account already exists"));
        }
        self.get(&id)
    }

    pub fn get(&self, id: &str) -> Result<User> {
        self.db
            .lock()
            .query_row(&format!("SELECT {USER_COLUMNS} FROM users WHERE id = ?1"), [id], read_user)
            .optional()?
            .ok_or_else(|| Error::not_found("user"))
    }

    pub fn list(&self) -> Result<Vec<User>> {
        let connection = self.db.lock();
        let mut statement = connection.prepare(&format!("SELECT {USER_COLUMNS} FROM users ORDER BY username"))?;
        let users = statement.query_map([], read_user)?.collect::<rusqlite::Result<_>>()?;
        Ok(users)
    }

    /// Change role or disabled state. The last active owner cannot be removed.
    pub fn update(&self, id: &str, role: Role, disabled: bool) -> Result<User> {
        self.db.transaction(|tx| {
            let changed = tx.execute(
                "UPDATE users SET role = ?2, disabled = ?3 WHERE id = ?1",
                params![id, role.as_str(), disabled],
            )?;
            if changed == 0 {
                return Err(Error::not_found("user"));
            }
            if disabled {
                tx.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
            }
            require_an_owner(tx)
        })?;
        self.get(id)
    }

    /// Set which environments an account can use. `None` means all of them.
    pub fn share(&self, id: &str, environments: Option<&[String]>) -> Result<User> {
        self.db.transaction(|tx| {
            let changed =
                tx.execute("UPDATE users SET restricted = ?2 WHERE id = ?1", params![id, environments.is_some()])?;
            if changed == 0 {
                return Err(Error::not_found("user"));
            }
            tx.execute("DELETE FROM environment_access WHERE user_id = ?1", [id])?;
            for environment in environments.unwrap_or_default() {
                tx.execute(
                    "INSERT OR IGNORE INTO environment_access (user_id, environment_id) VALUES (?1, ?2)",
                    [id, environment],
                )?;
            }
            Ok(())
        })?;
        self.get(id)
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.db.transaction(|tx| {
            if tx.execute("DELETE FROM users WHERE id = ?1", [id])? == 0 {
                return Err(Error::not_found("user"));
            }
            require_an_owner(tx)
        })
    }

    /// Set a new password, clear any lockout and end every session of the account.
    pub fn set_password(&self, id: &str, password: &Sensitive) -> Result<()> {
        let hash = hash_password(password)?;
        self.db.transaction(|tx| {
            let changed = tx.execute(
                "UPDATE users SET password_hash = ?2, failed_logins = 0, locked_until = NULL WHERE id = ?1",
                params![id, hash],
            )?;
            if changed == 0 {
                return Err(Error::not_found("user"));
            }
            tx.execute("DELETE FROM sessions WHERE user_id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn check_password(&self, id: &str, password: &Sensitive) -> Result<bool> {
        let hash: String =
            self.db.lock().query_row("SELECT password_hash FROM users WHERE id = ?1", [id], |r| r.get(0))?;
        Ok(verify_password(password, &hash))
    }

    /// Verify a name and password. The caller finishes with [`Accounts::complete_login`].
    pub fn check_credentials(&self, username: &str, password: &Sensitive) -> Result<User> {
        let rejected = || Error::new(ErrorKind::Unauthorized, "wrong username or password");
        let row: Option<(String, String, bool, Option<String>)> = self
            .db
            .lock()
            .query_row(
                "SELECT id, password_hash, disabled, locked_until FROM users WHERE username = ?1",
                [username],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((id, hash, disabled, locked_until)) = row else {
            // Spend the same time as a real check, so usernames cannot be probed.
            let _ = hash_password(&Sensitive::new("timing-equalizer"));
            return Err(rejected());
        };
        if locked_until.is_some_and(|until| until > now()) {
            return Err(Error::new(ErrorKind::Unauthorized, "too many failed attempts; try again later"));
        }
        if !verify_password(password, &hash) {
            self.record_failure(&id)?;
            return Err(rejected());
        }
        if disabled {
            return Err(rejected());
        }
        self.get(&id)
    }

    /// Count a wrong password or code, and lock the account after too many.
    pub fn record_failure(&self, id: &str) -> Result<()> {
        let until = to_timestamp(Utc::now() + Duration::minutes(self.policy.lockout_minutes));
        self.db.lock().execute(
            "UPDATE users SET
               locked_until = CASE WHEN failed_logins + 1 >= ?2 THEN ?3 ELSE NULL END,
               failed_logins = CASE WHEN failed_logins + 1 >= ?2 THEN 0 ELSE failed_logins + 1 END
             WHERE id = ?1",
            params![id, self.policy.max_failed_logins, until],
        )?;
        Ok(())
    }

    /// Open a session after every check has passed. Returns the session token.
    pub fn complete_login(&self, id: &str) -> Result<String> {
        self.db.lock().execute(
            "UPDATE users SET failed_logins = 0, locked_until = NULL, last_login_at = ?2 WHERE id = ?1",
            params![id, now()],
        )?;
        self.open_session(id)
    }

    /// Accept a time step only once and only forwards. False if it was used.
    pub fn use_mfa_step(&self, id: &str, step: i64) -> Result<bool> {
        let changed = self
            .db
            .lock()
            .execute("UPDATE users SET mfa_last_step = ?2 WHERE id = ?1 AND mfa_last_step < ?2", params![id, step])?;
        Ok(changed == 1)
    }

    pub fn use_recovery_code(&self, id: &str, code: &str) -> Result<bool> {
        let used = self
            .db
            .lock()
            .execute("DELETE FROM recovery_codes WHERE user_id = ?1 AND code_hash = ?2", [id, &token_hash(code)])?;
        Ok(used == 1)
    }

    pub fn enable_mfa(&self, id: &str, step: i64, recovery_codes: &[String]) -> Result<()> {
        self.db.transaction(|tx| {
            tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [id])?;
            for code in recovery_codes {
                tx.execute("INSERT INTO recovery_codes (code_hash, user_id) VALUES (?1, ?2)", [&token_hash(code), id])?;
            }
            tx.execute("UPDATE users SET mfa_enabled = 1, mfa_last_step = ?2 WHERE id = ?1", params![id, step])?;
            Ok(())
        })
    }

    /// Switch the second step off and forget its secret and recovery codes.
    pub fn disable_mfa(&self, id: &str) -> Result<()> {
        self.db.transaction(|tx| {
            if tx.execute("UPDATE users SET mfa_enabled = 0 WHERE id = ?1", [id])? == 0 {
                return Err(Error::not_found("user"));
            }
            tx.execute("DELETE FROM recovery_codes WHERE user_id = ?1", [id])?;
            tx.execute("DELETE FROM secrets WHERE id = ?1", [SecretStore::mfa_id(id)])?;
            Ok(())
        })
    }

    pub fn open_session(&self, user_id: &str) -> Result<String> {
        let token = random_token();
        let expires = to_timestamp(Utc::now() + Duration::hours(self.policy.session_hours));
        let connection = self.db.lock();
        connection.execute("DELETE FROM sessions WHERE expires_at < ?1", [now()])?;
        connection.execute(
            "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
            params![token_hash(&token), user_id, now(), expires],
        )?;
        Ok(token)
    }

    pub fn authenticate(&self, token: &str) -> Result<User> {
        let id: Option<String> = self
            .db
            .lock()
            .query_row(
                "SELECT u.id FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.expires_at > ?2 AND u.disabled = 0",
                [token_hash(token), now()],
                |r| r.get(0),
            )
            .optional()?;
        self.get(&id.ok_or_else(|| Error::new(ErrorKind::Unauthorized, "please sign in"))?)
    }

    pub fn logout(&self, token: &str) -> Result<()> {
        self.db.lock().execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash(token)])?;
        Ok(())
    }
}

fn require_an_owner(tx: &rusqlite::Transaction) -> Result<()> {
    let owners: i64 =
        tx.query_row("SELECT count(*) FROM users WHERE role = 'owner' AND disabled = 0", [], |r| r.get(0))?;
    if owners == 0 {
        return Err(Error::conflict("there must be at least one active owner"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(accounts: &Accounts, username: &str, password: &Sensitive) -> Result<(User, String)> {
        let user = accounts.check_credentials(username, password)?;
        let token = accounts.complete_login(&user.id)?;
        Ok((user, token))
    }

    fn accounts() -> Accounts {
        Accounts::new(Db::in_memory().unwrap(), SecurityConfig { max_failed_logins: 2, ..Default::default() })
    }

    fn secret(value: &str) -> Sensitive {
        Sensitive::new(value)
    }

    #[test]
    fn login_logout_and_session() {
        let accounts = accounts();
        accounts.create_first_owner("sabarin", &secret("correct horse")).unwrap();
        assert!(accounts.create_first_owner("other", &secret("correct horse")).is_err());
        let (user, token) = login(&accounts, "SABARIN", &secret("correct horse")).unwrap();
        assert_eq!(accounts.authenticate(&token).unwrap().id, user.id);
        accounts.logout(&token).unwrap();
        assert!(accounts.authenticate(&token).is_err());
    }

    #[test]
    fn locks_after_repeated_failures() {
        let accounts = accounts();
        let user = accounts.create_first_owner("owner", &secret("correct horse")).unwrap();
        for _ in 0..2 {
            assert!(login(&accounts, "owner", &secret("wrong password")).is_err());
        }
        let error = login(&accounts, "owner", &secret("correct horse")).unwrap_err();
        assert!(error.message.contains("too many"));
        accounts.set_password(&user.id, &secret("another horse")).unwrap();
        login(&accounts, "owner", &secret("another horse")).unwrap();
    }

    #[test]
    fn keeps_one_owner_and_ends_sessions() {
        let accounts = accounts();
        let owner = accounts.create_first_owner("owner", &secret("correct horse")).unwrap();
        assert!(accounts.delete(&owner.id).is_err());
        assert!(accounts.update(&owner.id, Role::Viewer, false).is_err());
        assert_eq!(accounts.get(&owner.id).unwrap().role, Role::Owner);
        let viewer = accounts.create("viewer", &secret("correct horse"), Role::Viewer).unwrap();
        let token = accounts.open_session(&viewer.id).unwrap();
        accounts.update(&viewer.id, Role::Viewer, true).unwrap();
        assert!(accounts.authenticate(&token).is_err());
        assert!(login(&accounts, "viewer", &secret("correct horse")).is_err());
    }

    #[test]
    fn validates_input() {
        let accounts = accounts();
        assert!(accounts.create("a b", &secret("correct horse"), Role::Viewer).is_err());
        assert!(accounts.create("abc", &secret("short"), Role::Viewer).is_err());
    }
}
