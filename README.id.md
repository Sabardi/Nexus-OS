# NEXUS OS

**Satu dashboard untuk banyak environment browser yang terpisah, masing-masing dengan jalur internet sendiri, dan hanya memakai proxy milik Anda.**

[English](README.md) · [Instalasi (Inggris)](INSTALLATION.md) · [Keamanan (Inggris)](SECURITY.md) · [Roadmap (Inggris)](ROADMAP.md)

![Profil browser di dashboard NEXUS](docs/images/profiles.png)

NEXUS OS adalah program self-hosted untuk Windows, Linux, dan macOS. Bentuknya satu file: jalankan, lalu dashboard terbuka di browser. Walau namanya OS, ini aplikasi, bukan sistem operasi.

> **Status: 0.1.0, tahap awal.** Baca [Yang sudah diuji](#yang-sudah-diuji) sebelum mengandalkannya.

## Yang bisa dilakukan

- **Profil browser terpisah.** Cookie, login, penyimpanan, dan ekstensi tidak pernah tercampur. Memakai Chrome, Edge, Chromium, atau Brave yang sudah terpasang.
- **Jalur per environment.** Lewat proxy, proxy dengan cadangan yang Anda setujui, atau langsung. Jika proxy wajib gagal, trafik diblokir, tidak pernah pindah diam-diam ke koneksi langsung.
- **Proxy milik sendiri.** Proxy bawaan HTTP, HTTPS CONNECT, dan SOCKS5, atau proxy di server Anda. Daftar proxy publik sengaja tidak didukung.
- **Automation.** Buka, klik, ketik, tunggu, periksa, dan screenshot, manual atau terjadwal.
- **Node.** Komputer lain melaporkan kondisinya ke dashboard. Node hanya menerima daftar perintah baca yang tetap, bukan perintah shell.
- **Tim dan audit.** Empat peran, dan catatan audit yang memperlihatkan jika ada catatan yang diubah.
- **Cadangan terenkripsi**, plus kloning, pemulihan, dan folder sampah.
- **Bahasa Indonesia dan Inggris**, terang dan gelap.

## Jaringan Anda tidak disentuh

NEXUS dibuat untuk komputer yang Anda akses lewat Remote Desktop. NEXUS membaca pengaturan jaringan, tetapi **tidak punya kode untuk mengubah** route, DNS, adaptor, alamat IP, aturan firewall, atau layanan RDP. Proxy tidak bisa memakai port RDP, SSH, dan port management lain.

Ini mengurangi risiko, bukan janji bahwa sesi RDP tidak akan pernah putus. Jaringan, pembaruan, dan program lain tetap bisa memutusnya.

## Mulai

1. Ambil program untuk sistem Anda, atau [bangun sendiri](DEVELOPMENT.md).
2. Jalankan: klik dua kali `nexus.exe` di Windows, atau `./nexus` di sistem lain.
3. Dashboard terbuka di `http://127.0.0.1:7870`. Buat akun pemilik.
4. Buat environment, pilih jalurnya, lalu jalankan browsernya.

Tidak perlu hak administrator.

## Yang sudah diuji

| | Dibangun | Tes otomatis | Dicoba langsung |
|---|---|---|---|
| Linux x64 | ya | semua, dengan Chrome asli | seluruh dashboard |
| Windows x64 | ya | semua, dengan Chrome asli, di Windows Server 2025 | belum, juga **belum lewat Remote Desktop** |
| macOS | belum | belum | belum |

Firefox bisa dipilih tetapi masih eksperimental dan belum diuji.

## Belum tersedia

Ditandai **Direncanakan** juga di dalam program: jendela desktop (Tauri), installer dan layanan sistem, aturan firewall untuk port proxy, DNS per environment, mengendalikan browser dan proxy di node, MFA, PostgreSQL, pembaruan otomatis.

## Lisensi

[Apache-2.0](LICENSE)
