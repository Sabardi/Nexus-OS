import type { Policy } from './types';

export const POLICIES: { id: Policy; en: string; id_: string; hintEn: string; hintId: string }[] = [
  { id: 'proxy_required', en: 'Proxy required', id_: 'Proxy wajib', hintEn: 'The browser opens only if the proxy works. If the proxy fails later, traffic is blocked.', hintId: 'Browser hanya terbuka jika proxy berfungsi. Jika proxy gagal di tengah jalan, trafik diblokir.' },
  { id: 'fail_closed', en: 'Block without proxy', id_: 'Blokir tanpa proxy', hintEn: 'The browser opens in any case, but nothing loads while the proxy is down.', hintId: 'Browser tetap terbuka, tetapi tidak ada yang dimuat selama proxy mati.' },
  { id: 'approved_failover', en: 'Backup proxy', id_: 'Proxy cadangan', hintEn: 'If the first proxy fails, the second one you choose takes over.', hintId: 'Jika proxy pertama gagal, proxy kedua pilihan Anda mengambil alih.' },
  { id: 'manual_direct', en: 'Direct connection', id_: 'Koneksi langsung', hintEn: "No proxy. Websites see this computer's own address.", hintId: 'Tanpa proxy. Situs melihat alamat IP komputer ini.' },
];
