import { RefreshCw, Save } from 'lucide-react';
import { api, useData } from '../api';
import { dateTime } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { BaselineCheck, NetworkReport, Operation, Section } from '../types';
import { Badge, Button, LoadError, PageHead, useAction, type Tone } from '../ui';

export function NetworkSafety() {
  const { t, tr, lang } = useI18n();
  const { can } = useSession();
  const report = useData<NetworkReport>('/network/report');
  const baseline = useData<BaselineCheck>('/network/baseline');
  const operations = useData<Operation[]>('/network/operations');
  const { busy, run } = useAction();
  const reload = () => Promise.all([report.refresh(), baseline.refresh()]);
  const rdp = report.data?.remote_desktop;
  const changes = baseline.data?.changes ?? [];
  const policy: Record<Operation['policy'], [Tone, string]> = {
    allowed: ['good', t('Allowed', 'Diizinkan')], requires_approval: ['warn', t('Asks you first', 'Minta persetujuan')], prohibited: ['bad', t('Impossible', 'Tidak mungkin')],
  };
  const risk = { low: t('Low', 'Rendah'), medium: t('Medium', 'Sedang'), high: t('High', 'Tinggi'), critical: t('Critical', 'Kritis') };
  const list = (section: Section<string[]> | undefined) => !section ? '…'
    : section.status === 'unavailable' ? <span className="muted">{section.value}</span>
    : section.value.length ? <ul className="plain">{section.value.map((line, i) => <li key={i}><code>{line}</code></li>)}</ul> : <span className="muted">{t('None', 'Tidak ada')}</span>;
  return (
    <>
      <PageHead title={t('Network safety', 'Keamanan jaringan')} lead={t('NEXUS reads your network settings but has no code to change them, including those of RDP.', 'NEXUS membaca pengaturan jaringan, tetapi tidak punya kode untuk mengubahnya, termasuk pengaturan RDP.')}>
        <Button disabled={busy.has('reload')} onClick={() => run('reload', reload)}><RefreshCw size={16} />{t('Check again', 'Periksa lagi')}</Button>
      </PageHead>
      <LoadError error={report.error ?? baseline.error} />
      <div className="split">
        <section className="panel">
          <h2>{t('Remote access', 'Akses jarak jauh')}</h2>
          {!rdp ? <p className="muted">{t('Reading the network. This can take a few seconds on Windows.', 'Membaca jaringan. Di Windows ini bisa beberapa detik.')}</p>
            : rdp.status === 'unavailable' ? <p className="muted">{rdp.value}</p>
            : <>
                <p><Badge tone={rdp.value.listening ? 'good' : 'idle'}>{rdp.value.listening ? t(`RDP is listening on port ${rdp.value.port}`, `RDP aktif di port ${rdp.value.port}`) : t(`No RDP service on port ${rdp.value.port}`, `Tidak ada layanan RDP di port ${rdp.value.port}`)}</Badge></p>
                {rdp.value.sessions.length > 0 && <pre>{rdp.value.sessions.join('\n')}</pre>}
              </>}
          {report.data && <p className="muted">{t('Proxies can never use these ports:', 'Port ini tidak bisa dipakai proxy:')} <code>{report.data.protected_ports.join(', ')}</code></p>}
        </section>
        <section className="panel">
          <h2>{t('Reference', 'Acuan')}</h2>
          {!baseline.data ? <p className="muted">…</p>
            : !baseline.data.saved ? <p>{t('Save the current settings while everything works. Later checks show what has changed since then.', 'Simpan pengaturan saat semuanya berfungsi. Pemeriksaan berikutnya menunjukkan apa yang berubah sejak itu.')}</p>
            : <>
                <p><Badge tone={changes.length ? 'warn' : 'good'}>{changes.length ? t(`${changes.length} settings differ`, `${changes.length} pengaturan berbeda`) : t('Unchanged', 'Tidak berubah')}</Badge> {t('since', 'sejak')} {dateTime(baseline.data.saved, lang)}</p>
                {Boolean(baseline.data.unchecked?.length) && <p className="muted">{t('Could not be read, so not compared:', 'Tidak bisa dibaca, jadi tidak dibandingkan:')} <code>{baseline.data.unchecked?.join(', ')}</code></p>}
                {changes.map((change) => <p key={change.setting} className="notice warn"><b>{change.setting}</b><br /><code>{change.before ?? '–'}</code> → <code>{change.after ?? '–'}</code></p>)}
              </>}
          {can('manage_settings') && <Button disabled={busy.has('save')} onClick={() => run('save', () => api('POST', '/network/baseline').then(baseline.refresh), t('Reference saved', 'Acuan disimpan'))}><Save size={16} />{baseline.data?.saved ? t('Replace reference', 'Ganti acuan') : t('Save reference', 'Simpan acuan')}</Button>}
        </section>
      </div>
      <h2 className="section-title">{t('What NEXUS may do to your network', 'Apa yang boleh dilakukan NEXUS pada jaringan Anda')}</h2>
      <div className="table-wrap"><table>
        <thead><tr><th>{t('Action', 'Tindakan')}</th><th>{t('Risk', 'Risiko')}</th><th>{t('Rule', 'Aturan')}</th><th>{t('How to undo', 'Cara membatalkan')}</th></tr></thead>
        <tbody>{operations.data?.map((operation) => (
          <tr key={operation.id}><td>{tr(operation.title)}</td><td>{risk[operation.risk]}</td><td><Badge tone={policy[operation.policy][0]}>{policy[operation.policy][1]}</Badge></td><td className="muted">{tr(operation.rollback)}</td></tr>
        ))}</tbody>
      </table></div>
      <h2 className="section-title">{t('Current settings', 'Pengaturan saat ini')}</h2>
      <dl className="report">
        <div><dt>{t('Adapters', 'Adaptor')}</dt><dd>{report.data ? <ul className="plain">{report.data.adapters.map((a) => <li key={a.name}><b>{a.name}</b> <code>{a.addresses.join(', ') || '–'}</code></li>)}</ul> : '…'}</dd></div>
        <div><dt>Gateway</dt><dd>{list(report.data?.gateways)}</dd></div>
        <div><dt>DNS</dt><dd>{list(report.data?.dns)}</dd></div>
        <div><dt>Route</dt><dd>{list(report.data?.routes)}</dd></div>
        <div><dt>{t('RDP firewall rules', 'Aturan firewall RDP')}</dt><dd>{list(report.data?.rdp_firewall)}</dd></div>
        <div><dt>{t('Connections', 'Koneksi')}</dt><dd>{report.data?.connections.status === 'available' ? t(`${report.data.connections.value.established} open, ${report.data.connections.value.listening} ports listening`, `${report.data.connections.value.established} terbuka, ${report.data.connections.value.listening} port mendengarkan`) : '–'}</dd></div>
      </dl>
    </>
  );
}
