import { Download, Radar, Search, Stethoscope, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { Checks } from '../Checks';
import { dateTime } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { CheckResult, EgressAddresses, IpAnswer, IpMetadata, NetworkInspection, Proxy } from '../types';
import { Badge, Button, Dialog, FormDialog, LoadError, PageHead, useAction } from '../ui';
import { saveFile } from './Environments';

export function Connection() {
  const { t, lang } = useI18n();
  const { can } = useSession();
  const { data: proxies } = useData<Proxy[]>('/proxies');
  const history = useData<NetworkInspection[]>('/network/history');
  const [proxy, setProxy] = useState('');
  const [addresses, setAddresses] = useState<EgressAddresses | null>(null);
  const [checks, setChecks] = useState<CheckResult[] | null>(null);
  const [open, setOpen] = useState<NetworkInspection | null>(null);
  const [clearing, setClearing] = useState(false);
  const { busy, run } = useAction(history.refresh);
  const subject = { proxy_id: proxy || null };
  const way = (name: string | null) => name || t('Direct connection', 'Koneksi langsung');
  return (
    <>
      <PageHead title={t('IP and connection', 'IP dan koneksi')} lead={t('Which address websites see, who it belongs to, and whether DNS and connections work. Nothing is changed.', 'Alamat mana yang dilihat situs, milik siapa, dan apakah DNS serta koneksi berfungsi. Tidak ada yang diubah.')} />
      <LoadError error={history.error} />
      <div className="filters">
        <select aria-label={t('Connection', 'Koneksi')} value={proxy} onChange={(e) => { setProxy(e.target.value); setAddresses(null); setChecks(null); }}>
          <option value="">{way(null)}</option>
          {proxies?.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <Button kind="primary" disabled={busy.has('ip')} onClick={() => run('ip', async () => setAddresses(await api('POST', '/network/ip', subject)))}><Radar size={16} />{busy.has('ip') ? t('Checking…', 'Memeriksa…') : t('Check public IP', 'Periksa IP publik')}</Button>
        <Button disabled={busy.has('diagnose')} onClick={() => run('diagnose', async () => setChecks(await api('POST', '/network/diagnostics', subject)))}><Stethoscope size={16} />{busy.has('diagnose') ? t('Testing…', 'Menguji…') : t('Test DNS and connection', 'Uji DNS dan koneksi')}</Button>
      </div>
      <p className="muted">{t('Only the test services in your settings are contacted. WebRTC is tested in the Fingerprint Lab, because it needs a browser.', 'Hanya layanan uji di pengaturan Anda yang dihubungi. WebRTC diuji di Fingerprint Lab, karena membutuhkan browser.')}</p>
      <div className="split">
        {addresses && <Addresses value={addresses} />}
        {checks && <section className="panel"><h2>{t('DNS and connection', 'DNS dan koneksi')}</h2><Checks items={checks} /></section>}
      </div>
      {Boolean(history.data?.length) && <>
        <div className="section-head">
          <h2>{t('History', 'Riwayat')}</h2>
          <div className="actions">
            <Button onClick={() => saveFile('network-history.json', JSON.stringify(history.data, null, 2))}><Download size={16} />{t('Export', 'Ekspor')}</Button>
            {can('manage_settings') && <Button onClick={() => setClearing(true)}><Trash2 size={16} />{t('Delete all', 'Hapus semua')}</Button>}
          </div>
        </div>
        <div className="table-wrap"><table>
          <thead><tr><th>{t('Connection', 'Koneksi')}</th><th>IPv4</th><th>IPv6</th><th>{t('Time', 'Waktu')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
          <tbody>{history.data?.map((item) => (
            <tr key={item.id}>
              <td><b>{way(item.title)}</b><small>{item.kind === 'ip' ? t('Public IP', 'IP publik') : t('DNS and connection', 'DNS dan koneksi')}</small></td>
              {item.kind === 'ip'
                ? <><td><code>{item.report.v4.address ?? '–'}</code></td><td><code>{item.report.v6.address ?? '–'}</code></td></>
                : <td colSpan={2}>{t(`${item.report.filter((c) => c.outcome === 'pass').length} of ${item.report.length} passed`, `${item.report.filter((c) => c.outcome === 'pass').length} dari ${item.report.length} sesuai`)}</td>}
              <td>{dateTime(item.created_at, lang)}</td>
              <td className="row-actions"><Button onClick={() => setOpen(item)}>{t('Details', 'Detail')}</Button></td>
            </tr>
          ))}</tbody>
        </table></div>
      </>}
      {open && <Dialog title={way(open.title)} onClose={() => setOpen(null)}><div className="body">{open.kind === 'ip' ? <Addresses value={open.report} /> : <Checks items={open.report} />}</div></Dialog>}
      {clearing && <FormDialog danger title={t('Delete the network history?', 'Hapus riwayat jaringan?')} submit={t('Delete', 'Hapus')} onClose={() => { setClearing(false); void history.refresh(); }} onSubmit={() => api('DELETE', '/network/history')}><p>{t('This cannot be undone.', 'Tindakan ini tidak bisa dibatalkan.')}</p></FormDialog>}
    </>
  );
}

function Addresses({ value }: { value: EgressAddresses }) {
  const { t, lang } = useI18n();
  return (
    <section className="panel">
      <h2>{t('Public addresses', 'Alamat publik')}</h2>
      {value.endpoint && <p className="muted">{t('Proxy address:', 'Alamat proxy:')} <code>{value.endpoint}</code>. {t('Websites see the addresses below.', 'Situs melihat alamat di bawah ini.')}</p>}
      <Answer name="IPv4" answer={value.v4} />
      <Answer name="IPv6" answer={value.v6} />
      <small className="muted">{dateTime(value.checked_at, lang)}</small>
    </section>
  );
}

function Answer({ name, answer }: { name: string; answer: IpAnswer }) {
  const { t, tr } = useI18n();
  const [sources, setSources] = useState<IpMetadata[] | null>(null);
  const { busy, run } = useAction();
  const { address } = answer;
  if (!address) return <div><Badge tone="idle">{name}: {t('none', 'tidak ada')}</Badge>{answer.error && <small>{tr(answer.error)}</small>}</div>;
  return (
    <div className="stack">
      <div className="filters">
        <Badge tone="good">{name}</Badge><code>{address}</code>
        <Button disabled={busy.size > 0} title={t('Asks the public registry rdap.org about this address', 'Menanyakan alamat ini ke registry publik rdap.org')} onClick={() => run('who', async () => setSources(await api('POST', '/network/ip/metadata', { address })))}><Search size={15} />{busy.size > 0 ? t('Asking…', 'Menanyakan…') : t('Who owns it?', 'Milik siapa?')}</Button>
      </div>
      {sources?.map((source) => <Source key={source.source} value={source} />)}
    </div>
  );
}

function Source({ value }: { value: IpMetadata }) {
  const { t, tr } = useI18n();
  const place = [value.city, value.region, value.country].filter(Boolean).join(', ');
  const rows: [string, string | null][] = [
    [t('Organisation', 'Organisasi'), value.organisation], [t('Network number', 'Nomor jaringan'), value.asn ? `AS${value.asn}` : null],
    [value.source === 'RDAP' ? t('Country of registration', 'Negara pendaftaran') : t('Location', 'Lokasi'), place || null],
    [t('Range', 'Rentang'), value.network], [t('Type of allocation', 'Jenis alokasi'), value.allocation],
  ];
  return (
    <div>
      <b>{tr(value.source)}</b>
      {value.error ? <p className="notice warn">{tr(value.error)}</p> : <dl className="facts">{rows.map(([name, text]) => text && <div key={name}><dt>{name}</dt><dd>{text}</dd></div>)}</dl>}
      <small className="muted">{tr(value.limitation)}</small>
    </div>
  );
}
