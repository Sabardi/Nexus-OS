# NEXUS OS

**Satu dashboard untuk banyak environment browser yang terpisah, masing-masing dengan jalur internet sendiri, dan hanya memakai proxy milik Anda.**

[English](README.md) · [Instalasi (Inggris)](INSTALLATION.md) · [Keamanan (Inggris)](SECURITY.md) · [Roadmap (Inggris)](ROADMAP.md)

![Profil browser di dashboard NEXUS](docs/images/profiles.png)

NEXUS OS adalah program self-hosted untuk Windows, Linux, dan macOS. Pasang sebagai aplikasi desktop, atau jalankan sebagai satu file yang terbuka di browser. Walau namanya OS, ini aplikasi, bukan sistem operasi.

> **Status: 0.2.0, tahap awal.** Baca [Yang sudah diuji](#yang-sudah-diuji) sebelum mengandalkannya.

## Yang bisa dilakukan

- **Profil browser terpisah.** Cookie, login, penyimpanan, dan ekstensi tidak pernah tercampur. Memakai Chrome, Edge, Chromium, atau Brave yang sudah terpasang. Bisa membuat sampai 200 sekaligus, dengan label dan templat.
- **Jalur per environment.** Lewat proxy, proxy dengan cadangan yang Anda setujui, atau langsung. Jika proxy wajib gagal, trafik diblokir, tidak pernah pindah diam-diam ke koneksi langsung.
- **Koneksi server sendiri.** Pasang NEXUS di server, pilih "Bagikan koneksi ini", lalu tempel satu kode di komputer Anda. Browser Anda online lewat server itu, terenkripsi, tanpa menyewa proxy.
- **Proxy milik sendiri.** Proxy bawaan HTTP, HTTPS CONNECT, dan SOCKS5, atau proxy di server Anda. Daftar proxy publik sengaja tidak didukung.
- **Fingerprint Lab.** Lihat apa yang sebenarnya diberitahukan browser ke situs, apakah sesuai pengaturannya, dan apa bedanya dengan pemeriksaan lain. Ekspor ke JSON atau CSV.
- **Uji perangkat.** Buka profil dengan layar, sentuhan, dan teks user agent ponsel, tablet, laptop, atau desktop, seperti mode perangkat di alat pengembang browser. Nilai emulasi diberi label.
- **IP dan koneksi.** Alamat IPv4 dan IPv6 yang dilihat situs, pemilik terdaftarnya, serta uji DNS dan HTTPS.
- **Automation.** Buka, klik, ketik, tunggu, periksa, dan screenshot, manual atau terjadwal. Bisa dijeda dan dilanjutkan.
- **Node.** Komputer lain melaporkan kondisinya ke dashboard. Jika diizinkan pemiliknya, browser dan proxy di sana bisa dijalankan dari sini. Node hanya menerima daftar perintah tetap, bukan perintah shell.
- **Tim dan audit.** Empat peran, environment yang dibagikan ke orang tertentu, masuk dua langkah, dan catatan audit yang memperlihatkan jika ada catatan yang diubah.
- **Cadangan terenkripsi**, plus kloning, pemulihan, dan folder sampah.
- **Bahasa Indonesia dan Inggris**, terang dan gelap.

## Jaringan Anda tidak disentuh

NEXUS dibuat untuk komputer yang Anda akses lewat Remote Desktop. NEXUS membaca pengaturan jaringan, tetapi **tidak punya kode untuk mengubah** route, DNS, adaptor, alamat IP, aturan firewall, atau layanan RDP. Proxy tidak bisa memakai port RDP, SSH, dan port management lain.

Ini mengurangi risiko, bukan janji bahwa sesi RDP tidak akan pernah putus. Jaringan, pembaruan, dan program lain tetap bisa memutusnya.

## Yang bukan bagian NEXUS

Profil adalah data browser terpisah, bukan mesin virtual. NEXUS tidak menyamarkan komputer Anda sebagai perangkat keras lain, tidak memecahkan CAPTCHA, dan tidak menembus perlindungan layanan lain. Uji perangkat dipakai untuk memeriksa tampilan situs: prosesor, grafis, audio, font, dan alamat tetap asli, dan situs bisa melihat bahwa browser dikendalikan pengujian. Skor konsistensi bersifat teknis dan tidak menunjukkan apakah browser bisa dikenali.

## Mulai

1. Ambil programnya: masuk ke GitHub, buka proses terbaru yang berhasil di [Actions](https://github.com/Sabardi/nexus-os/actions/workflows/ci.yml), lalu unduh `NEXUS-OS-Mac`, `NEXUS-OS-Windows`, atau `NEXUS-OS-Linux`. Atau [bangun sendiri](DEVELOPMENT.md).
2. Pasang dan buka.
3. Buat akun pemilik.
4. Buat environment, pilih jalurnya, lalu jalankan browsernya.

Tidak perlu hak administrator.

## Yang sudah diuji

| | Tes otomatis | Aplikasi desktop dipasang dan dibuka oleh tes | Dicoba langsung |
|---|---|---|---|
| Linux x64 | semua, dengan Chrome asli | ya | seluruh dashboard |
| Windows x64 | semua, dengan Chrome asli, di Windows Server 2025 | ya | belum, juga **belum lewat Remote Desktop** |
| macOS (Intel dan Apple silicon) | semua, dengan Chrome asli, di Apple silicon | ya, di Intel | belum |

Firefox bisa dipilih tetapi masih eksperimental dan belum diuji.

## Belum tersedia

Ditandai **Direncanakan** juga di dalam program: berjalan otomatis saat komputer menyala, aturan firewall untuk port proxy, DNS per environment, PostgreSQL, pembaruan otomatis.

## Lisensi

[Apache-2.0](LICENSE)
