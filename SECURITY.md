# Security

## Report a problem

Use **Security → Report a vulnerability** on the GitHub page of this project. Please do not open a public issue, and do not include real passwords, keys or addresses. Only the newest version gets fixes.

## How NEXUS protects you

- The dashboard listens on `127.0.0.1` only. Any other address requires TLS.
- Passwords are hashed with Argon2id. Accounts lock for a while after repeated failures. Roles are checked on the server.
- Session cookies are HttpOnly and SameSite=Strict. State changes need an extra header, and unknown host names are refused.
- Proxy passwords and profile backups are encrypted with XChaCha20-Poly1305. The key is in `keys/master.key`, or in `NEXUS_MASTER_KEY`.
- Audit records are chained by hash, so a changed or missing record is detected.
- Proxies refuse management ports, and by default private addresses and the computer itself.
- Two-step sign-in with an authenticator app. Codes work once, and recovery codes are stored as hashes.
- A shared server connection uses TLS. The code contains the fingerprint of the certificate and a random password, so another server cannot take its place. Treat the code like a password.
- Nodes sign every request and accept only a fixed list of commands. Starting and stopping browsers or proxies works only if the owner of the node allowed it there.
- The page for browser inspections exists only while an inspection runs, on this computer, under a random address. Results stay in your database and are deleted after the time you set.
- The owner of an IP address is looked up only when you press the button. The registry service rdap.org then learns that address.

## Known limits

- Someone with your user account on the computer, or an administrator, can read the data folder, including `keys/master.key`. Use disk encryption. Windows DPAPI and system keychains are planned.
- The loopback gateway of a running browser has no password. On a computer shared by several people, another local user could send traffic through it.
- The browser itself stores cookies the way it always does; NEXUS encrypts only backups.
- Text typed by a workflow is stored in the database without extra encryption. Sign in once by hand instead of putting a password in a workflow.
- An attacker who can write to the database and knows the program could rebuild the whole audit chain. Export the log regularly if that matters.
- Think twice before you open the dashboard to a network, and turn on two-step sign-in first.
- During a device test or automation, the browser has an automation port on this computer. Other programs of the same user could use it.
- The program files are not code-signed yet.
- No independent security review has been done.
