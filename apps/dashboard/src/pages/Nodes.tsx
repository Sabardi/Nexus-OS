import { Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { ago, bytes } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { Inventory, Membership, Node, NodeCommand } from '../types';
import { Badge, Button, Check, CopyText, Dialog, Field, Empty, FormDialog, LoadError, PageHead, useAction, type Tone } from '../ui';

interface Token { token: string; code: string; minutes: number; remote_ready: boolean; port: number }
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
      <PageHead title="Node" lead={t('Your other computers and servers. See their status, and start or stop their browsers and proxies if you allowed that there.', 'Komputer dan server Anda yang lain. Lihat statusnya, serta jalankan atau hentikan browser dan proxy di sana jika sudah Anda izinkan.')}>
        {manage && <Button kind="primary" disabled={busy.size > 0} onClick={() => run('token', async () => setOpen({ kind: 'token', token: await api<Token>('POST', '/nodes/token') }))}><Plus size={16} />{t('Add node', 'Tambah node')}</Button>}
      </PageHead>
      <LoadError error={error} />
      {manage && <ThisComputer />}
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

/** Whether this computer is itself a node of another NEXUS. */
function ThisComputer() {
  const { t, tr } = useI18n();
  const { data, refresh } = useData<Membership>('/membership', 5000);
  const { busy, run } = useAction(refresh);
  const [open, setOpen] = useState<'join' | 'leave' | null>(null);
  const close = () => { setOpen(null); void refresh(); };
  if (!data) return null;
  return (
    <section className="panel">
      <div className="section-head">
        <p>{data.controller ? <>{t('This computer reports to', 'Komputer ini melapor ke')} <code>{data.controller}</code></> : t('This computer is not a node of another NEXUS.', 'Komputer ini bukan node dari NEXUS lain.')}</p>
        {data.controller ? <Button onClick={() => setOpen('leave')}>{t('Leave', 'Keluar')}</Button> : <Button onClick={() => setOpen('join')}>{t('Join another NEXUS', 'Gabung ke NEXUS lain')}</Button>}
      </div>
      {data.controller && <Check checked={data.remote_control} onChange={(allowed) => { if (!busy.size) void run('allow', () => api('POST', '/membership/remote-control', { allowed })); }} label={t('It may start and stop browsers and proxies here', 'NEXUS itu boleh menjalankan dan menghentikan browser dan proxy di sini')} hint={t('Never the network, the firewall, RDP or other programs.', 'Tidak pernah menyentuh jaringan, firewall, RDP, atau program lain.')} />}
      {data.problem && <p className="notice warn">{tr(data.problem)}</p>}
      {open === 'join' && <JoinDialog onClose={close} />}
      {open === 'leave' && <FormDialog danger title={t('Stop reporting?', 'Berhenti melapor?')} submit={t('Leave', 'Keluar')} onClose={close} onSubmit={() => api('DELETE', '/membership')}><p>{t('The other NEXUS can no longer see or control this computer. You need a new code to return.', 'NEXUS lain tidak bisa lagi melihat atau mengendalikan komputer ini. Perlu kode baru untuk kembali.')}</p></FormDialog>}
    </section>
  );
}

function JoinDialog({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const [code, setCode] = useState('');
  const [name, setName] = useState('');
  const [allowed, setAllowed] = useState(false);
  return (
    <FormDialog title={t('Join another NEXUS', 'Gabung ke NEXUS lain')} submit={t('Join', 'Gabung')} onClose={onClose} onSubmit={() => api('POST', '/membership', { code, name, remote_control: allowed })}>
      <Field label={t('Code from the other NEXUS', 'Kode dari NEXUS lain')} hint={t('There: Nodes, "Add node".', 'Di sana: Node, "Tambah node".')}>{(id, hint) => <textarea id={id} aria-describedby={hint} required autoFocus rows={4} spellCheck={false} placeholder="nexus-node-…" value={code} onChange={(e) => setCode(e.target.value)} />}</Field>
      <Field label={t('Name of this computer', 'Nama komputer ini')}>{(id) => <input id={id} required maxLength={80} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
      <Check checked={allowed} onChange={setAllowed} label={t('It may start and stop browsers and proxies here', 'NEXUS itu boleh menjalankan dan menghentikan browser dan proxy di sini')} hint={t('You can change this at any time.', 'Bisa diubah kapan saja.')} />
    </FormDialog>
  );
}

function TokenDialog({ token, onClose }: { token: Token; onClose: () => void }) {
  const { t } = useI18n();
  return (
    <Dialog wide title={t('Connect another computer', 'Hubungkan komputer lain')} onClose={onClose}>
      <div className="body">
        {!token.remote_ready && <p className="notice warn">{t('NEXUS currently accepts connections from this computer only. To connect others, set up TLS first: see "Remote nodes" in INSTALLATION.md.', 'Saat ini NEXUS hanya menerima koneksi dari komputer ini. Untuk menghubungkan komputer lain, siapkan TLS dulu: lihat bagian "Remote nodes" di INSTALLATION.md.')}</p>}
        <p>{t(`On the other computer, open NEXUS, go to Nodes, choose "Join another NEXUS" and paste this code. It works once, for ${token.minutes} minutes.`, `Di komputer lain, buka NEXUS, masuk ke Node, pilih "Gabung ke NEXUS lain", lalu tempel kode ini. Berlaku sekali, selama ${token.minutes} menit.`)}</p>
        <CopyText text={token.code} />
        <details><summary>{t('Server without a screen? Use commands.', 'Server tanpa layar? Pakai perintah.')}</summary>
        <pre>{`nexus agent enroll --controller https://HOST:${token.port} --ca-file ca.pem --name MY-SERVER --token ${token.token}\nnexus agent run`}</pre></details>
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
    network_inspection: t('Network inspection', 'Pemeriksaan jaringan'), service_management: t('System service', 'Layanan sistem'), firewall_adapter: 'Firewall', dns_policy: t('DNS policy', 'Kebijakan DNS'), virtualization: t('Virtual machines', 'Mesin virtual'), remote_control: t('Remote control', 'Kendali jarak jauh'),
  };
  return <ul className="feed">{items.map((item) => <li key={item.id}><Badge tone={CAPABILITY_TONE[item.status]!}>{status[item.status]}</Badge><p><b>{names[item.id] ?? item.id}</b><small>{tr(item.detail)}</small></p></li>)}</ul>;
}

function NodeDialog({ node, onClose }: { node: Node; onClose: () => void }) {
  const { t, tr, lang } = useI18n();
  const { can } = useSession();
  const { data, refresh } = useData<NodeCommand[]>(can('inspect_network') ? `/nodes/${node.id}/commands` : null, 3000);
  const { run, busy } = useAction(refresh);
  const actions = [['ping', t('Ping', 'Ping')], ['network_report', t('Network report', 'Laporan jaringan')], ['browser_report', t('Browser report', 'Laporan browser')]] as const;
  const controllable = node.online && node.capabilities.some((c) => c.id === 'remote_control' && c.status === 'supported');
  const command = (action: string, target?: string) => run(target ?? action, () => api('POST', `/nodes/${node.id}/commands`, { action, target }));
  // Every control command answers with the new state of the node.
  const inventory = data?.find((c) => c.status === 'succeeded' && c.result !== null && typeof c.result === 'object' && 'profiles' in c.result)?.result as Inventory | undefined;
  const waiting = data?.some((c) => c.status === 'queued' || c.status === 'sent') ?? false;
  const failed = data?.[0]?.status === 'failed' ? (data[0].result as { error?: string } | null)?.error : undefined;
  const row = (kind: 'profile' | 'proxy', item: { id: string; name: string }, detail: string | null, running: boolean) => (
    <li key={item.id}><Badge tone={running ? 'good' : 'idle'}>{running ? t('Running', 'Berjalan') : t('Stopped', 'Berhenti')}</Badge><p><b>{item.name}</b>{detail && <small>{detail}</small>}</p>
      <Button disabled={waiting || busy.has(item.id)} onClick={() => command(`${running ? 'stop' : 'start'}_${kind}`, item.id)}>{running ? t('Stop', 'Hentikan') : t('Start', 'Jalankan')}</Button></li>
  );
  return (
    <Dialog wide title={node.name} onClose={onClose}>
      <div className="body">
        {can('manage_nodes') && <>
          <h3>{t('Browsers and proxies there', 'Browser dan proxy di sana')}</h3>
          {!controllable ? <p className="muted">{t('To start and stop things from here, open NEXUS on that computer and allow it on the Nodes page.', 'Untuk menjalankan dan menghentikan dari sini, buka NEXUS di komputer itu dan izinkan di halaman Node.')}</p> : <>
            <p className="actions"><Button disabled={waiting} onClick={() => command('inventory')}>{waiting ? t('Waiting for the node…', 'Menunggu node…') : inventory ? t('Refresh', 'Perbarui') : t('Show', 'Tampilkan')}</Button></p>
            {failed && <p className="notice bad" role="alert">{tr(failed)}</p>}
            {inventory && <ul className="feed">
              {inventory.profiles.map((p) => row('profile', p, p.environment, p.status.state === 'running'))}
              {inventory.proxies.filter((p) => p.status !== 'external').map((p) => row('proxy', p, 'Proxy', p.status === 'running'))}
            </ul>}
            {inventory && inventory.profiles.length + inventory.proxies.length === 0 && <p>{t('Nothing has been created on that computer yet.', 'Belum ada yang dibuat di komputer itu.')}</p>}
          </>}
        </>}
        <h3>{t('Capabilities', 'Kemampuan')}</h3>
        <Capabilities items={node.capabilities} />
        {can('manage_nodes') && <>
          <h3>{t('Reports', 'Laporan')}</h3>
          <p className="muted">{t('These only read. There is no command that runs a program of your choice.', 'Ini hanya membaca. Tidak ada perintah untuk menjalankan program sembarang.')}</p>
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
