import { ClipboardCopy, Download, ScanSearch, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { Checks } from '../Checks';
import { csv, dateTime } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { Difference, Inspection, InspectionSummary, Profile, Property, PropertyCategory, PropertyStatus } from '../types';
import { Badge, Button, Check, Empty, Field, LoadError, PageHead, Tabs, useAction, type Tone } from '../ui';
import { saveFile } from './Environments';

type Tab = 'inspect' | 'history' | 'compare';

const show = (value: unknown): string => {
  if (value === null || value === undefined) return '–';
  if (Array.isArray(value)) return value.length ? value.map(show).join(', ') : '[]';
  if (typeof value === 'object') return Object.entries(value).map(([key, item]) => `${key}: ${show(item)}`).join('\n');
  return String(value);
};

export function FingerprintLab() {
  const { t } = useI18n();
  const history = useData<InspectionSummary[]>('/fingerprint/history');
  const [tab, setTab] = useState<Tab>('inspect');
  const [report, setReport] = useState<Inspection | null>(null);
  return (
    <>
      <PageHead title="Fingerprint Lab" lead={t('See what your browser really tells websites, and whether that fits its settings.', 'Lihat apa yang sebenarnya diberitahukan browser Anda ke situs, dan apakah itu sesuai pengaturannya.')} />
      <LoadError error={history.error} />
      <Tabs<Tab> value={tab} onChange={setTab} tabs={[['inspect', t('Inspection', 'Pemeriksaan')], ['history', t('History', 'Riwayat')], ['compare', t('Compare', 'Bandingkan')]]} />
      {tab === 'inspect' && <>
        <Inspect onDone={(result) => { setReport(result); void history.refresh(); }} />
        {report && <Report item={report} />}
      </>}
      {tab === 'history' && <History items={history.data ?? []} refresh={history.refresh} onOpen={(item) => { setReport(item); setTab('inspect'); }} />}
      {tab === 'compare' && <Compare items={history.data ?? []} />}
    </>
  );
}

function Inspect({ onDone }: { onDone: (result: Inspection) => void }) {
  const { t } = useI18n();
  const { can } = useSession();
  const { data: profiles, error } = useData<Profile[]>('/profiles', 5000);
  const [chosen, setChosen] = useState('');
  const [device, setDevice] = useState(false);
  const { busy, run } = useAction();
  const profile = profiles?.find((p) => p.id === chosen) ?? profiles?.[0];
  if (error) return <LoadError error={error} />;
  if (!can('run_profiles')) return <p className="muted">{t('Your role can read inspections in the history.', 'Peran Anda bisa membaca hasil di riwayat.')}</p>;
  if (profiles?.length === 0) return <Empty title={t('No profiles yet', 'Belum ada profil')}><p><a href="#/profiles">{t('Create a browser profile first', 'Buat profil browser dulu')}</a></p></Empty>;
  const running = profile !== undefined && profile.status.state !== 'stopped';
  return (
    <section className="panel">
      <div className="filters">
        <select aria-label={t('Profile', 'Profil')} value={profile?.id ?? ''} onChange={(e) => { setChosen(e.target.value); setDevice(false); }}>
          {profiles?.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <Button kind="primary" disabled={!profile || running || busy.size > 0} onClick={() => profile && run('inspect', async () => onDone(await api('POST', '/fingerprint/inspect', { profile_id: profile.id, device: device && Boolean(profile.device_id) })))}>
          <ScanSearch size={16} />{busy.size > 0 ? t('Inspecting…', 'Memeriksa…') : t('Inspect', 'Periksa')}
        </Button>
      </div>
      {profile?.device_id && <Check checked={device} onChange={setDevice} label={t('With its device settings (emulated)', 'Dengan pengaturan perangkatnya (emulasi)')} />}
      <p className="muted">{running
        ? t('Close the browser of this profile first.', 'Tutup dulu browser profil ini.')
        : t('NEXUS opens the browser of this profile for some seconds, reads its values on this computer and closes it. The results are not sent anywhere.', 'NEXUS membuka browser profil ini beberapa detik, membaca nilainya di komputer ini, lalu menutupnya. Hasilnya tidak dikirim ke mana pun.')}</p>
    </section>
  );
}

function useNames() {
  const { t } = useI18n();
  const categories: Record<PropertyCategory, string> = {
    navigator: t('Browser and language', 'Browser dan bahasa'), screen: t('Screen', 'Layar'), graphics: t('Graphics', 'Grafis'), audio: 'Audio', fonts: 'Font',
    storage: t('Storage', 'Penyimpanan'), api: t('Browser functions', 'Fungsi browser'),
  };
  const statuses: Record<PropertyStatus, [Tone, string]> = {
    supported: ['good', t('Measured', 'Terukur')], unsupported: ['idle', t('Not in this browser', 'Tidak ada di browser ini')], restricted: ['warn', t('Restricted', 'Dibatasi')],
    unavailable: ['idle', t('Unavailable', 'Tidak tersedia')], not_tested: ['idle', t('Not tested', 'Belum diuji')],
  };
  return { categories, statuses };
}

function Report({ item }: { item: Inspection }) {
  const { t, tr, lang } = useI18n();
  const { categories, statuses } = useNames();
  const { run } = useAction();
  const { properties, consistency, computer, device } = item.report;
  const file = `inspection-${item.title.replace(/[^\w-]+/g, '-')}-${item.created_at.slice(0, 10)}`;
  const summary = () => [
    `NEXUS OS · ${item.title} · ${dateTime(item.created_at, lang)}`,
    `${t('Technical consistency', 'Konsistensi teknis')}: ${item.score ?? '–'}`,
    ...consistency.checks.map((c) => `[${c.outcome}] ${tr(c.detail)}${c.found ? ` (${c.found})` : ''}`), '',
    ...properties.map((p) => `${p.id}${p.emulated ? ' [emulated]' : ''}: ${p.status === 'supported' ? show(p.value).replaceAll('\n', '; ') : p.status}`),
  ].join('\n');
  const table = () => csv([
    ['category', 'id', 'status', 'value', 'emulated', 'method', 'limitation', 'at'],
    ...properties.map((p) => [p.category, p.id, p.status, p.value, p.emulated, p.method, p.limitation, p.at]),
  ]);
  return (
    <>
      <div className="section-head">
        <h2>{item.title} <small className="muted">{dateTime(item.created_at, lang)}</small></h2>
        <div className="actions">
          <Button onClick={() => run('copy', () => navigator.clipboard.writeText(summary()), t('Report copied', 'Laporan disalin'))}><ClipboardCopy size={16} />{t('Copy', 'Salin')}</Button>
          <Button onClick={() => saveFile(`${file}.json`, JSON.stringify(item, null, 2))}><Download size={16} />JSON</Button>
          <Button onClick={() => saveFile(`${file}.csv`, table(), 'text/csv')}><Download size={16} />CSV</Button>
        </div>
      </div>
      {device && <p className="notice warn">{t(`Device test with "${device}". Values marked as emulated were chosen, not measured. Processor, graphics, audio and fonts are those of this computer.`, `Uji perangkat dengan "${device}". Nilai bertanda emulasi adalah pilihan, bukan hasil ukur. Prosesor, grafis, audio, dan font tetap milik komputer ini.`)}</p>}
      <div className="split">
        <section className="panel">
          <h2>{t('Technical consistency', 'Konsistensi teknis')} <span>{consistency.score === null ? '–' : `${consistency.score}%`}</span></h2>
          <Checks items={consistency.checks} />
          <p className="muted">{t('The share of passed checks. It does not say whether websites can recognise this browser.', 'Persentase pemeriksaan yang sesuai. Angka ini tidak menunjukkan apakah situs bisa mengenali browser ini.')}</p>
        </section>
        <section className="panel">
          <h2>{t('This computer', 'Komputer ini')}</h2>
          <dl className="stack">
            <div><dt>{t('System', 'Sistem')}</dt><dd>{computer.system} ({computer.architecture})</dd></div>
            <div><dt>{t('Processor threads', 'Thread prosesor')}</dt><dd>{computer.processors ?? '–'}</dd></div>
            <div><dt>{t('Direct public address', 'Alamat publik langsung')}</dt><dd><code>{computer.direct_ip ?? '–'}</code></dd></div>
            <div><dt>{t('Address through the proxy', 'Alamat lewat proxy')}</dt><dd><code>{computer.egress_ip ?? '–'}</code></dd></div>
          </dl>
        </section>
      </div>
      {(Object.keys(categories) as PropertyCategory[]).map((category) => {
        const rows = properties.filter((p) => p.category === category);
        return rows.length > 0 && (
          <details key={category} open={category === 'navigator'}>
            <summary><b>{categories[category]}</b> <small className="muted">{rows.length}</small></summary>
            <div className="table-wrap"><table className="values">
              <thead><tr><th>{t('Property', 'Properti')}</th><th>{t('Value', 'Nilai')}</th><th>Status</th><th>{t('How it was read', 'Cara membaca')}</th></tr></thead>
              <tbody>{rows.map((p: Property) => (
                <tr key={p.id}>
                  <td><code>{p.id}</code></td>
                  <td>{p.status === 'supported' ? <div className="value">{show(p.value)}</div> : '–'}</td>
                  <td>{p.emulated ? <Badge tone="warn">{t('Emulated', 'Emulasi')}</Badge> : <Badge tone={statuses[p.status][0]}>{statuses[p.status][1]}</Badge>}<small>{new Date(p.at).toLocaleTimeString()}</small></td>
                  <td><code>{p.method}</code>{p.limitation && <small>{tr(p.limitation)}</small>}</td>
                </tr>
              ))}</tbody>
            </table></div>
          </details>
        );
      })}
    </>
  );
}

function History({ items, refresh, onOpen }: { items: InspectionSummary[]; refresh: () => unknown; onOpen: (item: Inspection) => void }) {
  const { t, lang } = useI18n();
  const { can } = useSession();
  const { busy, run } = useAction(refresh);
  if (!items.length) return <Empty title={t('No inspections yet', 'Belum ada pemeriksaan')} />;
  return (
    <div className="table-wrap"><table>
      <thead><tr><th>{t('Profile', 'Profil')}</th><th>{t('Technical consistency', 'Konsistensi teknis')}</th><th>{t('Time', 'Waktu')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
      <tbody>{items.map((item) => (
        <tr key={item.id}>
          <td><b>{item.title}</b></td><td>{item.score === null ? '–' : `${item.score}%`}</td><td>{dateTime(item.created_at, lang)}</td>
          <td className="row-actions">
            <Button onClick={() => run(item.id, async () => onOpen(await api('GET', `/fingerprint/history/${item.id}`)))}>{t('Open', 'Buka')}</Button>
            {can('manage_environments') && <Button kind="icon" title={t('Delete', 'Hapus')} aria-label={t('Delete', 'Hapus')} disabled={busy.has(item.id)} onClick={() => run(item.id, () => api('DELETE', `/fingerprint/history/${item.id}`))}><Trash2 size={16} /></Button>}
          </td>
        </tr>
      ))}</tbody>
    </table></div>
  );
}

function Compare({ items }: { items: InspectionSummary[] }) {
  const { t, lang } = useI18n();
  const [pair, setPair] = useState({ first: items[1]?.id ?? '', second: items[0]?.id ?? '' });
  const [all, setAll] = useState(false);
  if (items.length < 2) return <Empty title={t('Two inspections are needed', 'Dibutuhkan dua hasil pemeriksaan')}><p>{t('Inspect two profiles, or one profile twice.', 'Periksa dua profil, atau satu profil dua kali.')}</p></Empty>;
  const choice = (key: 'first' | 'second', label: string) => (
    <Field label={label}>{(id) => <select id={id} value={pair[key]} onChange={(e) => setPair({ ...pair, [key]: e.target.value })}>{items.map((i) => <option key={i.id} value={i.id}>{i.title} · {dateTime(i.created_at, lang)}</option>)}</select>}</Field>
  );
  return (
    <>
      <div className="cols">{choice('first', t('First', 'Pertama'))}{choice('second', t('Second', 'Kedua'))}</div>
      <Check checked={all} onChange={setAll} label={t('Show equal values as well', 'Tampilkan juga nilai yang sama')} />
      <Differences key={`${pair.first}${pair.second}`} {...pair} all={all} />
    </>
  );
}

function Differences({ first, second, all }: { first: string; second: string; all: boolean }) {
  const { t } = useI18n();
  const { data, error } = useData<Difference[]>(`/fingerprint/compare?first=${first}&second=${second}`);
  const relations: Record<Difference['relation'], [Tone, string]> = {
    same: ['good', t('Same', 'Sama')], different: ['warn', t('Different', 'Berbeda')], unsupported: ['idle', t('Not in every browser', 'Tidak selalu tersedia')], unknown: ['idle', t('Unknown', 'Tidak diketahui')],
  };
  const rows = data?.filter((d) => all || d.relation !== 'same');
  return (
    <>
      <LoadError error={error} />
      <div className="table-wrap"><table className="values">
        <thead><tr><th>{t('Property', 'Properti')}</th><th>{t('Result', 'Hasil')}</th><th>{t('First', 'Pertama')}</th><th>{t('Second', 'Kedua')}</th></tr></thead>
        <tbody>{rows?.map((d) => (
          <tr key={d.id}><td><code>{d.id}</code></td><td><Badge tone={relations[d.relation][0]}>{relations[d.relation][1]}</Badge></td><td><div className="value">{show(d.first)}</div></td><td><div className="value">{show(d.second)}</div></td></tr>
        ))}</tbody>
      </table>
      {rows?.length === 0 && <p className="muted pad">{t('All values are the same.', 'Semua nilai sama.')}</p>}</div>
    </>
  );
}
