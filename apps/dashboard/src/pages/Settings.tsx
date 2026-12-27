import { DatabaseBackup } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';
import { api, useData } from '../api';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { SettingsView } from '../types';
import { Badge, Button, Check, Field, FormDialog, LoadError, PageHead, useAction, type Tone } from '../ui';
import { Capabilities } from './Nodes';
import { DisableTwoStep, EnableTwoStep } from './TwoStep';

export function Settings() {
  const { t, tr } = useI18n();
  const { can, user, reload } = useSession();
  const [twoStep, setTwoStep] = useState(false);
  const { data, error, refresh } = useData<SettingsView>('/settings');
  const { busy, run, toast } = useAction(refresh);
  const [form, setForm] = useState<SettingsView['settings'] | null>(null);
  const [password, setPassword] = useState(false);
  useEffect(() => { if (data) setForm(data.settings); }, [data]);
  if (!data || !form) return <LoadError error={error} />;
  const editable = can('manage_settings');
  function save(event: FormEvent) {
    event.preventDefault();
    void run('save', () => api('PUT', '/settings', form), t('Settings saved', 'Pengaturan disimpan'));
  }
  const support: Record<string, [Tone, string]> = {
    native: ['good', t('Real setting', 'Pengaturan asli')], emulated: ['warn', t('Reported value only', 'Hanya nilai laporan')],
    diagnostic_only: ['idle', t('Not changed', 'Tidak diubah')], unsupported: ['idle', t('Not supported', 'Tidak didukung')],
  };
  const names: Record<string, string> = {
    storage: t('Browser data', 'Data browser'), language: t('Language', 'Bahasa'), screen: t('Window size', 'Ukuran jendela'), webrtc: 'WebRTC', user_agent: 'User agent',
    timezone: t('Time zone', 'Zona waktu'), webgl: 'WebGL', canvas: 'Canvas', audio: 'Audio', fonts: 'Font', device_test: t('Device test', 'Uji perangkat'), hardware_identity: t('Hardware identity', 'Identitas perangkat'),
  };
  return (
    <>
      <PageHead title={t('Settings', 'Pengaturan')} lead={t('How this NEXUS works, and what it can do on this computer.', 'Cara kerja NEXUS ini, dan kemampuannya di komputer ini.')}>
        <Button onClick={() => setTwoStep(true)}>{user.mfa_enabled ? t('Two-step sign-in: on', 'Masuk dua langkah: aktif') : t('Turn on two-step sign-in', 'Aktifkan masuk dua langkah')}</Button>
        <Button onClick={() => setPassword(true)}>{t('Change my password', 'Ganti kata sandi saya')}</Button>
      </PageHead>
      <div className="split">
        <section className="panel">
          <h2>{t('General', 'Umum')}</h2>
          <form onSubmit={save}><fieldset className="bare" disabled={!editable}>
            <Field label={t('Address for testing the public IP', 'Alamat untuk menguji IP publik')} hint={t('A service that answers with your IP. Contacted only for proxy tests. You can use your own.', 'Layanan yang menjawab dengan IP Anda. Hanya dihubungi saat menguji proxy. Bisa memakai milik sendiri.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="url" required value={form.egress_echo_url} onChange={(e) => setForm({ ...form, egress_echo_url: e.target.value })} />}</Field>
            <Field label={t('Address for testing IPv6', 'Alamat untuk menguji IPv6')} hint={t('Used in IP and connection.', 'Dipakai di IP dan koneksi.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="url" required value={form.egress_echo_url_v6} onChange={(e) => setForm({ ...form, egress_echo_url_v6: e.target.value })} />}</Field>
            <Field label={t('Browser program (optional)', 'Program browser (opsional)')} hint={data.browsers.length ? `${t('Found:', 'Ditemukan:')} ${data.browsers.map((b) => `${b.kind} ${b.version ?? ''}`.trim()).join(', ')}` : t('No browser found.', 'Browser tidak ditemukan.')}>{(id, hint) => <input id={id} aria-describedby={hint} value={form.browser_path} onChange={(e) => setForm({ ...form, browser_path: e.target.value })} />}</Field>
            <Field label={t('Keep workflow history (days)', 'Simpan riwayat workflow (hari)')}>{(id) => <input id={id} type="number" min={1} max={3650} required value={form.run_retention_days} onChange={(e) => setForm({ ...form, run_retention_days: e.target.valueAsNumber || 0 })} />}</Field>
            <Field label={t('STUN server for WebRTC (optional)', 'Server STUN untuk WebRTC (opsional)')} hint={t('For example stun:stun.example.com:3478. Lets the lab see the public address that WebRTC shows.', 'Contoh stun:stun.example.com:3478. Agar lab bisa melihat alamat publik yang ditampilkan WebRTC.')}>{(id, hint) => <input id={id} aria-describedby={hint} value={form.stun_url} onChange={(e) => setForm({ ...form, stun_url: e.target.value })} />}</Field>
            <Field label={t('City database (optional)', 'Database kota (opsional)')} hint={t('Path of an MMDB file such as GeoLite2 City.', 'Lokasi file MMDB seperti GeoLite2 City.')}>{(id, hint) => <input id={id} aria-describedby={hint} value={form.geoip_city_db} onChange={(e) => setForm({ ...form, geoip_city_db: e.target.value })} />}</Field>
            <Field label={t('Network database (optional)', 'Database jaringan (opsional)')} hint={t('Path of an MMDB file such as GeoLite2 ASN.', 'Lokasi file MMDB seperti GeoLite2 ASN.')}>{(id, hint) => <input id={id} aria-describedby={hint} value={form.geoip_asn_db} onChange={(e) => setForm({ ...form, geoip_asn_db: e.target.value })} />}</Field>
            <Check checked={form.keep_network_history} onChange={(keep) => setForm({ ...form, keep_network_history: keep })} label={t('Keep a history of IP and connection checks', 'Simpan riwayat pemeriksaan IP dan koneksi')} />
            <Field label={t('Keep inspections (days)', 'Simpan hasil pemeriksaan (hari)')}>{(id) => <input id={id} type="number" min={1} max={3650} required value={form.inspection_retention_days} onChange={(e) => setForm({ ...form, inspection_retention_days: e.target.valueAsNumber || 0 })} />}</Field>
            {editable && <Button type="submit" kind="primary" disabled={busy.has('save')}>{t('Save', 'Simpan')}</Button>}
          </fieldset></form>
        </section>
        <section className="panel">
          <h2>{t('Storage and access', 'Penyimpanan dan akses')}</h2>
          <dl className="stack">
            <div><dt>{t('Data folder', 'Folder data')}</dt><dd><code>{data.data_dir}</code></dd></div>
            <div><dt>{t('Dashboard address', 'Alamat dashboard')}</dt><dd><code>{data.address}</code> {data.tls ? 'TLS' : t('this computer only', 'hanya komputer ini')}</dd></div>
          </dl>
          <p className="muted">{t('Keep a copy of the "keys" folder in a safe place. Without it, stored passwords and profile backups cannot be read.', 'Simpan salinan folder "keys" di tempat aman. Tanpa itu, kata sandi tersimpan dan cadangan profil tidak bisa dibaca.')}</p>
          {editable && <Button disabled={busy.has('backup')} onClick={() => run('backup', async () => { const { path } = await api<{ path: string }>('POST', '/system/backup'); toast('good', t(`Saved to ${path}`, `Disimpan di ${path}`)); })}><DatabaseBackup size={16} />{t('Back up the database', 'Cadangkan database')}</Button>}
        </section>
      </div>
      <div className="split">
        <section className="panel"><h2>{t('Features', 'Fitur')}</h2><Capabilities items={data.capabilities} /></section>
        <section className="panel">
          <h2>{t('What websites can see', 'Apa yang bisa dilihat situs')}</h2>
          <ul className="feed">{data.identity.map((item) => <li key={item.id}><Badge tone={support[item.support]![0]}>{support[item.support]![1]}</Badge><p><b>{names[item.id]}</b><small>{tr(item.detail)}</small></p></li>)}</ul>
        </section>
      </div>
      {twoStep && (user.mfa_enabled ? <DisableTwoStep onClose={() => { setTwoStep(false); void reload(); }} /> : <EnableTwoStep onClose={() => { setTwoStep(false); void reload(); }} />)}
      {password && <OwnPassword onClose={() => setPassword(false)} />}
    </>
  );
}

function OwnPassword({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const [form, setForm] = useState({ current: '', new: '' });
  return (
    <FormDialog title={t('Change my password', 'Ganti kata sandi saya')} submit={t('Save', 'Simpan')} onClose={onClose} onSubmit={() => api('POST', '/me/password', form)}>
      <Field label={t('Current password', 'Kata sandi saat ini')}>{(id) => <input id={id} type="password" required autoFocus autoComplete="current-password" value={form.current} onChange={(e) => setForm({ ...form, current: e.target.value })} />}</Field>
      <Field label={t('New password', 'Kata sandi baru')} hint={t('At least 10 characters.', 'Minimal 10 karakter.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="password" required minLength={10} autoComplete="new-password" value={form.new} onChange={(e) => setForm({ ...form, new: e.target.value })} />}</Field>
    </FormDialog>
  );
}
