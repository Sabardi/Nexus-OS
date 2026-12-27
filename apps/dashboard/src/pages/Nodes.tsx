import { Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { ago, bytes } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { Node, NodeCommand } from '../types';
import { Badge, Button, Dialog, Empty, FormDialog, LoadError, PageHead, useAction, type Tone } from '../ui';

interface Token { token: string; minutes: number; remote_ready: boolean; port: number }
type Open = { kind: 'token'; token: Token } | { kind: 'delete' | 'details'; id: string } | null;

export function Nodes() {
  const { t, lang } = useI18n();
  const { can } = useSession();
  const { data, error, refresh } = useData<Node[]>('/nodes', 5000);
  const { busy, run } = useAction(refresh);
  const [open, setOpen] = useState<Open>(null);
  const close = () => { setOpen(null); void refresh(); };
  const manage = can('manage_nodes');
  const node = open && 'id' in open ? data?.find((n) => n.id === open.id) : undefined;
  return (
    <>
      <PageHead title="Node" lead={t('Your other computers and servers. In this version they report their status; browsers and proxies still run on this computer.', 'Komputer dan server Anda yang lain. Di versi ini node melaporkan statusnya; browser dan proxy tetap berjalan di komputer ini.')}>
        {manage && <Button kind="primary" disabled={busy.size > 0} onClick={() => run('token', async () => setOpen({ kind: 'token', token: await api<Token>('POST', '/nodes/token') }))}><Plus size={16} />{t('Add node', 'Tambah node')}</Button>}
      </PageHead>
      <LoadError error={error} />
      {data?.length === 0 && <Empty title={t('No nodes yet', 'Belum ada node')}><p>{t('Install NEXUS on another computer and connect it with a one-time code.', 'Pasang NEXUS di komputer lain, lalu hubungkan dengan kode sekali pakai.')}</p></Empty>}
      <div className="cards">
        {data?.map((item) => (
          <article key={item.id} className="card">
            <header><h2>{item.name}</h2><Badge tone={item.online ? 'good' : 'bad'}>{item.online ? 'Online' : t('Offline', 'Offline')}</Badge></header>
            <dl>
              <div><dt>{t('System', 'Sistem')}</dt><dd>{item.os}</dd></div>
              <div><dt>Agent</dt><dd>{item.agent_version}</dd></div>
              <div><dt>{t('Last report', 'Laporan terakhir')}</dt><dd>{ago(item.last_heartbeat_at, lang)}</dd></div>
              {item.metrics && <>
                <div><dt>CPU</dt><dd>{item.metrics.cpu_percent.toFixed(0)}%</dd></div>
                <div><dt>{t('Memory', 'Memori')}</dt><dd>{bytes(item.metrics.memory_used)} / {bytes(item.metrics.memory_total)}</dd></div>
              </>}
            </dl>
            <footer>
              <Button onClick={() => setOpen({ kind: 'details', id: item.id })}>{t('Details', 'Detail')}</Button>
              {manage && <Button kind="icon" title={t('Remove', 'Lepas')} aria-label={t(`Remove ${item.name}`, `Lepas ${item.name}`)} onClick={() => setOpen({ kind: 'delete', id: item.id })}><Trash2 size={16} /></Button>}
            </footer>
          </article>
        ))}
      </div>
      {open?.kind === 'token' && <TokenDialog token={open.token} onClose={close} />}
      {open?.kind === 'details' && node && <NodeDialog node={node} onClose={close} />}
      {open?.kind === 'delete' && node && <FormDialog danger title={t(`Remove ${node.name}?`, `Lepas ${node.name}?`)} submit={t('Remove', 'Lepas')} onClose={close} onSubmit={() => api('DELETE', `/nodes/${node.id}`)}><p>{t('Its agent stops reporting and must be connected again to return.', 'Agent-nya berhenti melapor dan harus dihubungkan lagi untuk kembali.')}</p></FormDialog>}
    </>
  );
}

function TokenDialog({ token, onClose }: { token: Token; onClose: () => void }) {
  const { t } = useI18n();
  return (
    <Dialog wide title={t('Connect another computer', 'Hubungkan komputer lain')} onClose={onClose}>
      <div className="body">
        {!token.remote_ready && <p className="notice warn">{t('NEXUS currently accepts connections from this computer only. To connect others, set up TLS first: see "Remote nodes" in INSTALLATION.md.', 'Saat ini NEXUS hanya menerima koneksi dari komputer ini. Untuk menghubungkan komputer lain, siapkan TLS dulu: lihat bagian "Remote nodes" di INSTALLATION.md.')}</p>}
        <p>{t(`Run these on the other computer. The code works once, for ${token.minutes} minutes.`, `Jalankan ini di komputer lain. Kode berlaku sekali, selama ${token.minutes} menit.`)}</p>
        <pre>{`nexus agent enroll --controller https://HOST:${token.port} --ca-file ca.pem --name MY-SERVER --token ${token.token}\nnexus agent run`}</pre>
      </div>
      <footer><Button kind="primary" onClick={onClose}>{t('Done', 'Selesai')}</Button></footer>
    </Dialog>
  );
}

const CAPABILITY_TONE: Record<string, Tone> = { supported: 'good', planned: 'busy', unsupported: 'idle' };

export function Capabilities({ items }: { items: Node['capabilities'] }) {
  const { t, tr } = useI18n();
  const status: Record<string, string> = { supported: t('Available', 'Tersedia'), planned: t('Planned', 'Direncanakan'), unsupported: t('Not supported', 'Tidak didukung') };
  const names: Record<string, string> = {
    browser: 'Browser', proxy_engine: t('Proxy engine', 'Mesin proxy'), automation: 'Automation', resource_monitoring: t('Resource monitoring', 'Pemantauan resource'),
    network_inspection: t('Network inspection', 'Pemeriksaan jaringan'), service_management: t('System service', 'Layanan sistem'), firewall_adapter: 'Firewall', dns_policy: t('DNS policy', 'Kebijakan DNS'), virtualization: t('Virtual machines', 'Mesin virtual'),
  };
  return <ul className="feed">{items.map((item) => <li key={item.id}><Badge tone={CAPABILITY_TONE[item.status]!}>{status[item.status]}</Badge><p><b>{names[item.id] ?? item.id}</b><small>{tr(item.detail)}</small></p></li>)}</ul>;
}

function NodeDialog({ node, onClose }: { node: Node; onClose: () => void }) {
  const { t, lang } = useI18n();
  const { can } = useSession();
  const { data, refresh } = useData<NodeCommand[]>(can('inspect_network') ? `/nodes/${node.id}/commands` : null, 3000);
  const { run, busy } = useAction(refresh);
  const actions = [['ping', t('Ping', 'Ping')], ['network_report', t('Network report', 'Laporan jaringan')], ['browser_report', t('Browser report', 'Laporan browser')]] as const;
  return (
    <Dialog wide title={node.name} onClose={onClose}>
      <div className="body">
        <h3>{t('Capabilities', 'Kemampuan')}</h3>
        <Capabilities items={node.capabilities} />
        {can('manage_nodes') && <>
          <h3>{t('Ask the node', 'Minta ke node')}</h3>
          <p className="muted">{t('These are all the commands an agent accepts. They only read.', 'Hanya perintah ini yang diterima agent, dan semuanya hanya membaca.')}</p>
          <p className="actions">{actions.map(([action, label]) => <Button key={action} disabled={busy.has(action)} onClick={() => run(action, () => api('POST', `/nodes/${node.id}/commands`, { action }))}>{label}</Button>)}</p>
        </>}
        {data?.map((command) => (
          <details key={command.id}>
            <summary><code>{command.action}</code> {command.status} · {ago(command.created_at, lang)}</summary>
            {command.result !== null && <pre>{JSON.stringify(command.result, null, 2)}</pre>}
          </details>
        ))}
      </div>
    </Dialog>
  );
}
