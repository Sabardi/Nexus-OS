import { useEffect, useState } from 'react';
import { api } from '../api';
import { useI18n } from '../i18n';
import type { EgressReport, Proxy } from '../types';
import { Button, Check, CopyText, Dialog, Field, FormDialog } from '../ui';

/** Lets the user's other computers leave through the connection of this one. */
export function ShareDialog({ onShared, onClose }: { onShared: (proxy: Proxy) => void; onClose: () => void }) {
  const { t } = useI18n();
  const [name, setName] = useState(t('Shared connection', 'Koneksi bersama'));
  const [port, setPort] = useState(7880);
  return (
    <FormDialog title={t("Share this computer's connection", 'Bagikan koneksi komputer ini')} submit={t('Start sharing', 'Mulai berbagi')} onClose={onClose} keepOpen
      onSubmit={async () => onShared(await api('POST', '/proxies/share', { name, port, approve: true }))}>
      <p>{t('Do this on your server. Browsers on your other computers can then go online through this server, with its IP address.', 'Lakukan ini di server Anda. Browser di komputer Anda yang lain lalu bisa online lewat server ini, dengan alamat IP-nya.')}</p>
      <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
      <Field label="Port" hint={t('Any free port. Not the RDP or SSH port.', 'Port mana saja yang kosong. Jangan port RDP atau SSH.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="number" min={1024} max={65535} required value={port} onChange={(e) => setPort(e.target.valueAsNumber || 0)} />}</Field>
      <p className="muted">{t('NEXUS opens this port with encryption and a random password. RDP, routes, DNS and the firewall are not changed.', 'NEXUS membuka port ini dengan enkripsi dan kata sandi acak. RDP, route, DNS, dan firewall tidak diubah.')}</p>
    </FormDialog>
  );
}

export function CodeDialog({ proxy, onClose }: { proxy: Proxy; onClose: () => void }) {
  const { t, tr } = useI18n();
  const [host, setHost] = useState('');
  const [code, setCode] = useState('');
  const [error, setError] = useState('');
  useEffect(() => {
    api<{ address: string | null }>('GET', '/proxies/share')
      .then(({ address }) => setHost((typed) => typed || (address ?? '')))
      .catch(() => {});
  }, []);
  async function show() {
    setError('');
    try {
      setCode((await api<{ code: string }>('POST', `/proxies/${proxy.id}/code`, { host })).code);
    } catch (caught) {
      setError((caught as Error).message);
    }
  }
  return (
    <Dialog wide title={t('Code for your other computers', 'Kode untuk komputer Anda yang lain')} onClose={onClose}>
      <div className="body">
        <Field label={t('Public address of this server', 'Alamat publik server ini')} hint={t('The IP address or name you also use for RDP.', 'Alamat IP atau nama yang juga Anda pakai untuk RDP.')}>
          {(id, hint) => <input id={id} aria-describedby={hint} value={host} onChange={(e) => { setHost(e.target.value); setCode(''); }} />}
        </Field>
        {error && <p className="notice bad" role="alert">{tr(error)}</p>}
        {!code ? <p><Button kind="primary" disabled={!host.trim()} onClick={show}>{t('Show code', 'Tampilkan kode')}</Button></p> : <>
          <h3>{t('1. Copy this code', '1. Salin kode ini')}</h3>
          <CopyText text={code} />
          <p className="muted">{t('It contains the password. Give it only to your own computers.', 'Kode ini berisi kata sandi. Berikan hanya ke komputer Anda sendiri.')}</p>
          <h3>{t('2. Allow the port on this server', '2. Izinkan port di server ini')}</h3>
          <p>{t('NEXUS never changes the firewall. On Windows, run this yourself once in PowerShell as administrator. It only adds a rule and leaves RDP alone.', 'NEXUS tidak pernah mengubah firewall. Di Windows, jalankan ini sendiri satu kali di PowerShell sebagai administrator. Perintah ini hanya menambah aturan dan tidak menyentuh RDP.')}</p>
          <CopyText text={`New-NetFirewallRule -DisplayName "NEXUS ${proxy.port}" -Direction Inbound -Protocol TCP -LocalPort ${proxy.port} -Action Allow`} />
          <p className="muted">{t(`If your provider has its own firewall page, allow TCP ${proxy.port} there too.`, `Jika penyedia server punya halaman firewall sendiri, izinkan TCP ${proxy.port} di sana juga.`)}</p>
          <h3>{t('3. Paste the code on your computer', '3. Tempel kodenya di komputer Anda')}</h3>
          <p>{t('Proxy page, button "Use my server".', 'Halaman Proxy, tombol "Pakai server saya".')}</p>
        </>}
      </div>
      <footer><Button onClick={onClose}>{t('Done', 'Selesai')}</Button></footer>
    </Dialog>
  );
}

export function ConnectDialog({ onClose }: { onClose: () => void }) {
  const { t, tr } = useI18n();
  const [name, setName] = useState(t('My server', 'Server saya'));
  const [code, setCode] = useState('');
  const [own, setOwn] = useState(false);
  const [result, setResult] = useState<{ proxy: Proxy; report: EgressReport } | null>(null);
  if (result) {
    const { proxy, report } = result;
    return (
      <Dialog title={report.ok ? t('Connected', 'Terhubung') : t('Saved, but not reachable yet', 'Tersimpan, tetapi belum terhubung')} onClose={onClose}>
        <div className="body">
          {report.ok
            ? <p>{t(`Websites now see ${report.egress_ip} from every browser that uses "${proxy.name}". Choose it as the proxy of an environment.`, `Situs kini melihat ${report.egress_ip} dari setiap browser yang memakai "${proxy.name}". Pilih sebagai proxy di sebuah environment.`)}</p>
            : <>
                {report.problems.map((problem) => <p key={problem} className="notice bad">{tr(problem)}</p>)}
                <p>{t('Usually the port is still closed in the firewall of the server or its provider. Open it, then press "Test" on the Proxy page.', 'Biasanya port masih tertutup di firewall server atau penyedianya. Buka port itu, lalu tekan "Uji" di halaman Proxy.')}</p>
              </>}
        </div>
        <footer><Button kind="primary" onClick={onClose}>{t('Done', 'Selesai')}</Button></footer>
      </Dialog>
    );
  }
  return (
    <FormDialog title={t("Use my server's connection", 'Pakai koneksi server saya')} submit={t('Connect and test', 'Hubungkan dan uji')} onClose={onClose} keepOpen
      onSubmit={async () => setResult(await api('POST', '/proxies/connect', { name, code, ownership_confirmed: own }))}>
      <p>{t('On the server, open NEXUS, go to Proxy, choose "Share this connection" and copy the code.', 'Di server, buka NEXUS, masuk ke Proxy, pilih "Bagikan koneksi ini", lalu salin kodenya.')}</p>
      <Field label={t('Code from the server', 'Kode dari server')}>{(id) => <textarea id={id} required autoFocus rows={4} spellCheck={false} placeholder="nexus-server-…" value={code} onChange={(e) => setCode(e.target.value)} />}</Field>
      <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
      <Check checked={own} onChange={setOwn} label={t('This server is mine or lawfully assigned to me', 'Server ini milik saya atau dialokasikan secara sah untuk saya')} />
    </FormDialog>
  );
}
