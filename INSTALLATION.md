# Installation

NEXUS needs no administrator rights, installs no driver and changes no network setting. You need Chrome, Edge, Chromium or Brave on the same computer.

## Desktop app

Sign in to GitHub, open the newest successful run under [Actions](https://github.com/Sabardi/nexus-os/actions/workflows/ci.yml) and download the file for your system at the bottom of the page. The programs are not code-signed yet, so the first start needs one extra step.

- **Mac:** open the zip, then the `.dmg`, and drag NEXUS OS to Applications. Open it once. macOS refuses. Go to System Settings, Privacy & Security, and choose **Open Anyway**.
- **Windows:** open the zip and run the setup. If SmartScreen appears, choose More info, then Run anyway.
- **Linux (Ubuntu 24.04 or newer, Debian 13):** `sudo apt install ./NEXUS*.deb`

Closing the window keeps browsers and proxies running. Use **Quit** in the tray menu to stop everything.

The rest of this page is for the single program file, and for things both have in common.

## Windows

1. Put `nexus.exe` in a folder of your own, for example `C:\Users\you\NEXUS`.
2. Double-click it. A console window opens, then the dashboard. Keep the console window open: closing it stops NEXUS and its browsers.
3. The file is not code-signed, so SmartScreen may warn you. Compare the SHA-256 checksum first: `Get-FileHash nexus.exe`.

If Windows Firewall asks about access from other computers, you can choose Cancel: NEXUS uses only this computer by default.

## Linux and macOS

```sh
chmod +x nexus
./nexus
```

On a server without a screen, use `./nexus serve --no-open` and reach the dashboard through an SSH tunnel: `ssh -L 7870:127.0.0.1:7870 you@server`.

## First start

The console prints a setup link with a one-time code. The dashboard fills it in when NEXUS opens it for you. Create the owner account; the password needs at least 10 characters.

## Where the data is

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\NexusOS` |
| Linux | `~/.local/share/nexus-os` |
| macOS | `~/Library/Application Support/NexusOS` |

Change it with `--data-dir` or `NEXUS_DATA_DIR`. **Keep a safe copy of `keys/master.key`.** Without it, saved proxy passwords and profile backups cannot be read.

## Configuration

Copy [`config/app.example.toml`](config/app.example.toml) to `config.toml` in the data folder. It holds the server, security, protected port and log settings. Proxies are created in the dashboard, because their passwords must be encrypted. [`.env.example`](.env.example) lists the environment variables.

## Use the connection of your server

Browsers on your computer can go online through a server you own, with its IP address.

1. On the server, open NEXUS, go to **Proxies** and choose **Share this connection**. Pick a port that is not the RDP or SSH port.
2. Enter the public address of the server and copy the code. Allow the port in the firewall yourself; the dialog shows a command that only adds one rule. Some providers have a second firewall on their website.
3. On your computer, go to **Proxies**, choose **Use my server** and paste the code.
4. Choose this connection in an environment.

One server usually has one public address, so everything that uses it shares that address. If you run NEXUS and the browsers on the server itself, you need none of this: choose the direct connection there.

## Two-step sign-in

**Settings**, then **Turn on two-step sign-in**. Scan the code with an authenticator app and keep the recovery codes. An owner can switch it off for another person on the **Team** page.

## Remote nodes

A node is another computer that reports its health to your dashboard. The connection between them must be encrypted.

On the controller, name every address the nodes will use:

```sh
nexus tls-init --host nexus.example.lan --host 192.0.2.10
```

Add the lines it prints to `config.toml`, then restart NEXUS. It now listens on other addresses of this computer too. NEXUS does not open the firewall; allow port 7870 yourself, only for the computers that need it.

Copy the CA certificate it names (never a `.key` file) to the other computer. In the dashboard, open **Nodes** and choose **Add node**. If NEXUS runs on the other computer, paste the code there under **Nodes**, **Join another NEXUS**; the code contains the certificate. Its owner decides there whether you may start and stop browsers and proxies.

On a computer without the dashboard, run the shown commands:

```sh
nexus agent enroll --controller https://nexus.example.lan:7870 --ca-file ca.pem --name MY-SERVER --token TOKEN
nexus agent run
```

The token works once, for 15 minutes. Disable or remove the node in the dashboard to cut it off.

## Update

Stop NEXUS, replace the program file and start it again. If the database has to change, NEXUS stops and says so. `nexus migrate --approve` then makes a backup and updates it. The desktop app asks in a window instead.

## Remove

Stop NEXUS and delete the program file. Your data stays until you delete the data folder yourself.

## Problems

`nexus doctor` prints a read-only report of the computer. It contains IP addresses, so remove them before you share it.
