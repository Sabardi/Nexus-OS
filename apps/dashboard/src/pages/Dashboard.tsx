import { useData } from '../api';
import { PercentChart } from '../Chart';
import { ago, bytes, percent } from '../format';
import { useI18n } from '../i18n';
import type { Environment, InspectionSummary, Overview, Proxy } from '../types';
import { Badge, LoadError, PageHead } from '../ui';

export function Dashboard() {
  const { t, tr, lang } = useI18n();
  const { data, error } = useData<Overview>('/overview', 5000);
  const { data: environments } = useData<Environment[]>('/environments', 10_000);
  const { data: proxies } = useData<Proxy[]>('/proxies', 10_000);
  const { data: inspections } = useData<InspectionSummary[]>('/fingerprint/history', 30_000);
  if (!data) return <LoadError error={error} />;
  const last = data.history.at(-1);
  const problems = environments?.flatMap((e) => e.problems.map((problem) => ({ environment: e.name, problem }))) ?? [];
  const tested = proxies?.filter((p) => p.last_check) ?? [];
  const tiles = [
    { href: '#/profiles', label: t('Browsers open', 'Browser terbuka'), value: data.profiles_running, of: data.profiles },
    { href: '#/proxies', label: t('Proxies running', 'Proxy berjalan'), value: data.proxies_running, of: data.proxies },
    { href: '#/nodes', label: t('Nodes online', 'Node online'), value: data.nodes_online, of: data.nodes },
    { href: '#/environments', label: t('Environments', 'Environment'), value: data.environments },
  ];
  const waiting = t('Collecting data. The first values appear in a few seconds.', 'Mengumpulkan data. Nilai pertama muncul beberapa detik lagi.');
  return (
    <>
      <PageHead title={t('Overview', 'Ringkasan')} lead={t('What is running on this computer right now.', 'Apa yang sedang berjalan di komputer ini.')} />
      <LoadError error={error} />
      <div className="tiles">
        {tiles.map((tile) => (
          <a key={tile.href} href={tile.href}>
            <strong>{tile.value}{tile.of !== undefined && <small> / {tile.of}</small>}</strong>
            <span>{tile.label}</span>
          </a>
        ))}
      </div>
      <div className="split">
        <section className="panel">
          <h2>{t('Processor', 'Prosesor')} {last && <span>{last.cpu_percent.toFixed(0)}%</span>}</h2>
          <PercentChart label="CPU" empty={waiting} points={data.history.map((s) => ({ at: s.at, value: s.cpu_percent }))} />
        </section>
        <section className="panel">
          <h2>{t('Memory', 'Memori')} {last && <span>{bytes(last.memory_used)} / {bytes(last.memory_total)}</span>}</h2>
          <PercentChart label={t('Memory', 'Memori')} empty={waiting} points={data.history.map((s) => ({ at: s.at, value: percent(s.memory_used, s.memory_total) }))} />
        </section>
      </div>
      {last && (
        <dl className="facts">
          <div><dt>Disk</dt><dd>{bytes(last.disk_used)} / {bytes(last.disk_total)}</dd></div>
          <div><dt>{t('Download', 'Unduh')}</dt><dd>{bytes(last.network_down)}/s</dd></div>
          <div><dt>{t('Upload', 'Unggah')}</dt><dd>{bytes(last.network_up)}/s</dd></div>
          <div><dt>{t('Processes', 'Proses')}</dt><dd>{last.processes}</dd></div>
          <div><dt>{t('API response', 'Respons API')}</dt><dd>{data.api.average_ms.toFixed(1)} ms</dd></div>
          <div><dt>{t('API errors', 'Error API')}</dt><dd>{data.api.errors}</dd></div>
        </dl>
      )}
      <div className="split">
        <section className="panel">
          <h2>{t('Needs attention', 'Perlu diperhatikan')}</h2>
          {problems.length === 0
            ? <p className="muted">{t('No problems found in your environments.', 'Tidak ada masalah di environment Anda.')}</p>
            : <ul className="feed">{problems.map(({ environment, problem }) => (
                <li key={environment + problem}><Badge tone="warn">{environment}</Badge><p>{tr(problem)}</p></li>
              ))}</ul>}
        </section>
        <section className="panel">
          <h2>{t('Proxy health', 'Kesehatan proxy')} {tested.length > 0 && <span>{tested.filter((p) => p.last_check?.ok).length} / {tested.length}</span>}</h2>
          {tested.length === 0
            ? <p className="muted">{t('No proxy has been tested yet.', 'Belum ada proxy yang diuji.')} <a href="#/proxies">{t('Go to proxies', 'Buka proxy')}</a></p>
            : <ul className="feed compact">{tested.slice(0, 5).map((p) => (
                <li key={p.id}><Badge tone={p.last_check?.ok ? 'good' : 'bad'}>{p.last_check?.ok ? t('Working', 'Berfungsi') : t('Problem', 'Bermasalah')}</Badge><p>{p.name}</p><small>{ago(p.last_check?.checked_at ?? null, lang)}</small></li>
              ))}</ul>}
        </section>
        <section className="panel">
          <h2>{t('Browser inspections', 'Pemeriksaan browser')}</h2>
          {!inspections?.length
            ? <p className="muted">{t('No browser has been inspected yet.', 'Belum ada browser yang diperiksa.')} <a href="#/fingerprint">{t('Open the lab', 'Buka lab')}</a></p>
            : <ul className="feed compact">{inspections.slice(0, 5).map((i) => (
                <li key={i.id}><p>{i.title}</p><span>{i.score === null ? '–' : t(`${i.score}% consistent`, `${i.score}% konsisten`)}</span><small>{ago(i.created_at, lang)}</small></li>
              ))}</ul>}
        </section>
        {data.activity && (
          <section className="panel">
            <h2>{t('Recent activity', 'Aktivitas terbaru')}</h2>
            <ul className="feed compact">
              {data.activity.map((entry) => (
                <li key={entry.seq}><code>{entry.action}</code><p>{entry.target || entry.actor}</p><small>{ago(entry.at, lang)}</small></li>
              ))}
            </ul>
          </section>
        )}
      </div>
    </>
  );
}
