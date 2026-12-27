import { Download, ShieldCheck } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { dateTime } from '../format';
import { useI18n } from '../i18n';
import type { AuditEntry, LogLine } from '../types';
import { Badge, Button, LoadError, PageHead, Tabs, useAction, type Tone } from '../ui';
import { saveFile } from './Environments';

export function Activity() {
  const { t } = useI18n();
  const [tab, setTab] = useState<'audit' | 'logs'>('audit');
  return (
    <>
      <PageHead title={t('Logs and audit', 'Log dan audit')} lead={t('Who did what, and what the program reported. Passwords are never recorded.', 'Siapa melakukan apa, dan apa yang dilaporkan program. Kata sandi tidak pernah dicatat.')} />
      <Tabs value={tab} onChange={setTab} tabs={[['audit', 'Audit'], ['logs', t('Program log', 'Log program')]]} />
      {tab === 'audit' ? <Audit /> : <Logs />}
    </>
  );
}

function Audit() {
  const { t, tr, lang } = useI18n();
  const [search, setSearch] = useState('');
  const [older, setOlder] = useState<AuditEntry[]>([]);
  const query = `/audit?search=${encodeURIComponent(search)}`;
  const { data, error } = useData<AuditEntry[]>(query);
  const { busy, run, toast } = useAction();
  const rows = [...(data ?? []), ...older];
  const outcome: Record<AuditEntry['outcome'], [Tone, string]> = { success: ['good', t('Done', 'Berhasil')], denied: ['warn', t('Denied', 'Ditolak')], failure: ['bad', t('Failed', 'Gagal')] };
  async function verify() {
    const result = await api<{ entries: number; broken_at: number | null }>('GET', '/audit/verify');
    if (result.broken_at === null) toast('good', t(`${result.entries} entries checked, none altered`, `${result.entries} catatan diperiksa, tidak ada yang diubah`));
    else toast('bad', t(`Entry ${result.broken_at} was altered`, `Catatan nomor ${result.broken_at} telah diubah`));
  }
  return (
    <section>
      <div className="filters">
        <input type="search" aria-label={t('Search', 'Cari')} placeholder={t('Search', 'Cari')} value={search} onChange={(e) => { setSearch(e.target.value); setOlder([]); }} />
        <Button disabled={busy.has('verify')} onClick={() => run('verify', verify)}><ShieldCheck size={16} />{t('Check for tampering', 'Periksa keaslian')}</Button>
        <Button onClick={() => saveFile('nexus-audit.json', JSON.stringify(rows, null, 2))}><Download size={16} />{t('Export shown', 'Ekspor yang tampil')}</Button>
      </div>
      <LoadError error={error} />
      <div className="table-wrap"><table>
        <thead><tr><th>{t('Time', 'Waktu')}</th><th>{t('Who', 'Siapa')}</th><th>{t('Action', 'Tindakan')}</th><th>{t('Result', 'Hasil')}</th></tr></thead>
        <tbody>{rows.map((entry) => (
          <tr key={entry.seq}><td>{dateTime(entry.at, lang)}</td><td>{entry.actor}</td><td><code>{entry.action}</code><small>{entry.target}</small></td><td><Badge tone={outcome[entry.outcome][0]}>{outcome[entry.outcome][1]}</Badge>{entry.detail && <small>{tr(entry.detail)}</small>}</td></tr>
        ))}</tbody>
      </table>
      {data && rows.length === 0 && <p className="muted pad">{t('Nothing found.', 'Tidak ada hasil.')}</p>}</div>
      {rows.length > 0 && rows.length % 100 === 0 && <Button disabled={busy.has('more')} onClick={() => run('more', async () => {
        const page = await api<AuditEntry[]>('GET', `${query}&before=${rows.at(-1)!.seq}`);
        setOlder((all) => [...all, ...page]);
      })}>{t('Show older', 'Tampilkan yang lebih lama')}</Button>}
    </section>
  );
}

function Logs() {
  const { t } = useI18n();
  const [severity, setSeverity] = useState('info');
  const [search, setSearch] = useState('');
  const { data, error } = useData<LogLine[]>(`/logs?severity=${severity}&search=${encodeURIComponent(search)}`, 3000);
  return (
    <section>
      <div className="filters">
        <select aria-label={t('Level', 'Tingkat')} value={severity} onChange={(e) => setSeverity(e.target.value)}>
          <option value="info">{t('Everything', 'Semua')}</option><option value="warn">{t('Warnings and errors', 'Peringatan dan error')}</option><option value="error">{t('Errors only', 'Hanya error')}</option>
        </select>
        <input type="search" aria-label={t('Search', 'Cari')} placeholder={t('Search', 'Cari')} value={search} onChange={(e) => setSearch(e.target.value)} />
        <Button onClick={() => saveFile('nexus-log.json', JSON.stringify(data ?? [], null, 2))}><Download size={16} />{t('Export shown', 'Ekspor yang tampil')}</Button>
      </div>
      <LoadError error={error} />
      <ol className="log">{data?.map((line, index) => <li key={`${line.at}${index}`} className={line.severity}><time>{new Date(line.at).toLocaleTimeString()}</time><b>{line.severity}</b><span>{line.message}</span></li>)}</ol>
      {data?.length === 0 && <p className="muted">{t('Nothing found.', 'Tidak ada hasil.')}</p>}
    </section>
  );
}
