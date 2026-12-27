import { ArrowDown, ArrowUp, Pencil, Play, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, useData } from '../api';
import { ago, dateTime } from '../format';
import { useI18n } from '../i18n';
import { useSession } from '../session';
import type { Profile, Run, Step, Task } from '../types';
import { Badge, Button, Check, Dialog, Empty, Field, FormDialog, LoadError, PageHead, useAction, type Tone } from '../ui';

type Open = { kind: 'edit'; item?: Task } | { kind: 'delete'; item: Task } | { kind: 'run'; id: string } | null;

const TONES: Record<string, Tone> = { queued: 'busy', running: 'busy', succeeded: 'good', failed: 'bad', timed_out: 'bad', cancelled: 'idle' };

function useRunStatus() {
  const { t } = useI18n();
  const labels: Record<string, string> = {
    queued: t('Waiting', 'Menunggu'), running: t('Running', 'Berjalan'), succeeded: t('Succeeded', 'Berhasil'),
    failed: t('Failed', 'Gagal'), timed_out: t('Timed out', 'Waktu habis'), cancelled: t('Cancelled', 'Dibatalkan'),
  };
  return (run: Run) => <Badge tone={TONES[run.status] ?? 'idle'}>{labels[run.status] ?? run.status}</Badge>;
}

export function Automation() {
  const { t, tr, lang } = useI18n();
  const { can } = useSession();
  const tasks = useData<Task[]>('/automation/tasks', 5000);
  const runs = useData<Run[]>('/automation/runs', 2000);
  const { data: profiles } = useData<Profile[]>('/profiles');
  const { busy, run } = useAction(runs.refresh);
  const [open, setOpen] = useState<Open>(null);
  const status = useRunStatus();
  const close = () => { setOpen(null); void tasks.refresh(); void runs.refresh(); };
  const manage = can('manage_automation');
  const current = open?.kind === 'run' ? runs.data?.find((r) => r.id === open.id) : undefined;
  return (
    <>
      <PageHead title="Automation" lead={t('Repeatable steps in one of your browser profiles, by hand or on a schedule.', 'Langkah berulang di salah satu profil browser Anda, secara manual atau terjadwal.')}>
        {manage && <Button kind="primary" disabled={!profiles?.length} onClick={() => setOpen({ kind: 'edit' })}><Plus size={16} />{t('New workflow', 'Workflow baru')}</Button>}
      </PageHead>
      <LoadError error={tasks.error} />
      {tasks.data?.length === 0 ? (
        <Empty title={t('No workflows yet', 'Belum ada workflow')}>
          <p>{profiles?.length
            ? t('For example: open a page, check that a text appears, take a screenshot.', 'Contoh: buka halaman, pastikan sebuah teks muncul, lalu ambil screenshot.')
            : <>{t('Create a browser profile first.', 'Buat profil browser dulu.')} <a href="#/environments">{t('Go to environments', 'Buka environment')}</a></>}</p>
        </Empty>
      ) : (
        <div className="table-wrap"><table>
          <thead><tr><th>Workflow</th><th>{t('Profile', 'Profil')}</th><th>{t('Schedule', 'Jadwal')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
          <tbody>{tasks.data?.map((task) => (
            <tr key={task.id}>
              <td><b>{task.name}</b><small>{t(`${task.steps.length} steps`, `${task.steps.length} langkah`)}</small></td>
              <td>{profiles?.find((p) => p.id === task.profile_id)?.name}</td>
              <td>{task.interval_minutes
                ? task.enabled ? <>{t(`Every ${task.interval_minutes} min`, `Tiap ${task.interval_minutes} menit`)}{task.next_run_at && <small>{t('Next:', 'Berikutnya:')} {dateTime(task.next_run_at, lang)}</small>}</> : t('Paused', 'Dijeda')
                : t('Manual', 'Manual')}</td>
              <td className="row-actions">
                {can('run_automation') && <Button kind="primary" disabled={busy.has(task.id)} onClick={() => run(task.id, async () => setOpen({ kind: 'run', id: (await api<Run>('POST', `/automation/tasks/${task.id}/run`)).id }))}><Play size={15} />{t('Run now', 'Jalankan')}</Button>}
                {manage && <span className="icons">
                  <Button kind="icon" title={t('Edit', 'Ubah')} aria-label={t(`Edit ${task.name}`, `Ubah ${task.name}`)} onClick={() => setOpen({ kind: 'edit', item: task })}><Pencil size={16} /></Button>
                  <Button kind="icon" title={t('Delete', 'Hapus')} aria-label={t(`Delete ${task.name}`, `Hapus ${task.name}`)} onClick={() => setOpen({ kind: 'delete', item: task })}><Trash2 size={16} /></Button>
                </span>}
              </td>
            </tr>
          ))}</tbody>
        </table></div>
      )}
      {Boolean(runs.data?.length) && <>
        <h2 className="section-title">{t('Recent runs', 'Riwayat')}</h2>
        <div className="table-wrap"><table>
          <thead><tr><th>Workflow</th><th>Status</th><th>{t('Started', 'Mulai')}</th><th><span className="sr">{t('Actions', 'Tindakan')}</span></th></tr></thead>
          <tbody>{runs.data?.map((item) => (
            <tr key={item.id}>
              <td><b>{item.task_name}</b><small>{item.trigger === 'manual' ? t('By hand', 'Manual') : t('Scheduled', 'Terjadwal')}</small></td>
              <td>{status(item)}{item.error && item.status !== 'cancelled' && <small className="bad-text">{tr(item.error)}</small>}</td>
              <td>{ago(item.created_at, lang)}</td>
              <td className="row-actions"><Button onClick={() => setOpen({ kind: 'run', id: item.id })}>{t('Details', 'Detail')}</Button></td>
            </tr>
          ))}</tbody>
        </table></div>
      </>}
      {open?.kind === 'edit' && <TaskDialog item={open.item} profiles={profiles ?? []} onClose={close} />}
      {open?.kind === 'delete' && <FormDialog danger title={t(`Delete ${open.item.name}?`, `Hapus ${open.item.name}?`)} submit={t('Delete', 'Hapus')} onClose={close} onSubmit={() => api('DELETE', `/automation/tasks/${open.item.id}`)}><p>{t('Its run history is removed as well.', 'Riwayatnya juga ikut dihapus.')}</p></FormDialog>}
      {current && <RunDialog run={current} onClose={close} />}
    </>
  );
}

function RunDialog({ run, onClose }: { run: Run; onClose: () => void }) {
  const { t, tr } = useI18n();
  const { can } = useSession();
  const status = useRunStatus();
  const { run: act, busy } = useAction();
  return (
    <Dialog wide title={run.task_name} onClose={onClose}>
      <div className="body">
        <p>{status(run)}</p>
        {run.error && <p className="notice bad">{tr(run.error)}</p>}
        <ol className="log">{run.log.map((line, index) => <li key={index}><time>{new Date(line.at).toLocaleTimeString()}</time>{line.message}</li>)}</ol>
        {Object.entries(run.result).map(([name, value]) => (
          <section key={name} className="result">
            <h3>{name}</h3>
            {typeof value === 'string' ? <pre>{value}</pre> : <img src={`/api/automation/runs/${run.id}/files/${value.screenshot}`} alt={name} />}
          </section>
        ))}
      </div>
      {!run.finished_at && can('run_automation') && <footer><Button disabled={busy.size > 0} onClick={() => act('pause', () => api('POST', `/automation/runs/${run.id}/pause`, { paused: !run.paused }))}>{run.paused ? t('Continue', 'Lanjutkan') : t('Pause', 'Jeda')}</Button><Button kind="danger" disabled={busy.size > 0} onClick={() => act('cancel', () => api('POST', `/automation/runs/${run.id}/cancel`))}>{t('Cancel run', 'Batalkan')}</Button></footer>}
    </Dialog>
  );
}

const NEW_STEPS: Record<Step['action'], Step> = {
  goto: { action: 'goto', url: 'https://' }, wait_for: { action: 'wait_for', selector: '' }, click: { action: 'click', selector: '' },
  type: { action: 'type', selector: '', text: '' }, expect_text: { action: 'expect_text', text: '' },
  extract: { action: 'extract', selector: '', name: '' }, screenshot: { action: 'screenshot', name: 'screenshot' }, wait: { action: 'wait', ms: 1000 },
};

function TaskDialog({ item, profiles, onClose }: { item?: Task; profiles: Profile[]; onClose: () => void }) {
  const { t } = useI18n();
  const [form, setForm] = useState({
    name: item?.name ?? '', profile_id: item?.profile_id ?? profiles[0]?.id ?? '', headless: item?.headless ?? false,
    timeout_s: item?.timeout_s ?? 120, retry_limit: item?.retry_limit ?? 0, enabled: item?.enabled ?? true,
  });
  const [minutes, setMinutes] = useState(item?.interval_minutes?.toString() ?? '');
  // Keys keep each input with its step when steps are moved.
  const [steps, setSteps] = useState(() => (item?.steps ?? [NEW_STEPS.goto]).map((step, key) => ({ key, step })));
  const names: Record<Step['action'], string> = {
    goto: t('Open page', 'Buka halaman'), wait_for: t('Wait for element', 'Tunggu elemen'), click: t('Click', 'Klik'), type: t('Type text', 'Ketik teks'),
    expect_text: t('Text must appear', 'Teks harus muncul'), extract: t('Read text', 'Baca teks'), screenshot: 'Screenshot', wait: t('Pause (ms)', 'Jeda (ms)'),
  };
  const labels: Record<string, string> = { url: t('Address', 'Alamat'), selector: t('CSS selector', 'Selector CSS'), text: t('Text', 'Teks'), name: t('Result name', 'Nama hasil'), ms: 'ms' };
  const save = () => api(item ? 'PUT' : 'POST', item ? `/automation/tasks/${item.id}` : '/automation/tasks', { ...form, interval_minutes: minutes ? Number(minutes) : null, steps: steps.map((s) => s.step) });
  function move(index: number, by: number) {
    const next = [...steps];
    const [moved] = next.splice(index, 1);
    next.splice(index + by, 0, moved!);
    setSteps(next);
  }
  return (
    <FormDialog wide title={item ? t('Edit workflow', 'Ubah workflow') : t('New workflow', 'Workflow baru')} submit={item ? t('Save', 'Simpan') : t('Create', 'Buat')} onSubmit={save} onClose={onClose}>
      <div className="cols">
        <Field label={t('Name', 'Nama')}>{(id) => <input id={id} required autoFocus maxLength={80} value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />}</Field>
        <Field label={t('Browser profile', 'Profil browser')}>{(id) => <select id={id} value={form.profile_id} onChange={(e) => setForm({ ...form, profile_id: e.target.value })}>{profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}</select>}</Field>
      </div>
      <fieldset className="steps">
        <legend>{t('Steps', 'Langkah')}</legend>
        <ol>
          {steps.map(({ key, step }, index) => (
            <li key={key}>
              <select aria-label={t('Step type', 'Jenis langkah')} value={step.action} onChange={(e) => setSteps(steps.map((s) => (s.key === key ? { key, step: NEW_STEPS[e.target.value as Step['action']] } : s)))}>
                {Object.entries(names).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
              </select>
              {Object.entries(step).filter(([field]) => field !== 'action').map(([field, value]) => (
                <input key={field} aria-label={labels[field]} placeholder={labels[field]} required={!(step.action === 'type' && field === 'text')} type={field === 'ms' ? 'number' : 'text'} value={value}
                  onChange={(e) => setSteps(steps.map((s) => (s.key === key ? { key, step: { ...step, [field]: field === 'ms' ? e.target.valueAsNumber || 0 : e.target.value } as Step } : s)))} />
              ))}
              <span className="icons">
                <Button kind="icon" aria-label={t('Move up', 'Naikkan')} disabled={index === 0} onClick={() => move(index, -1)}><ArrowUp size={15} /></Button>
                <Button kind="icon" aria-label={t('Move down', 'Turunkan')} disabled={index === steps.length - 1} onClick={() => move(index, 1)}><ArrowDown size={15} /></Button>
                <Button kind="icon" aria-label={t('Remove step', 'Hapus langkah')} disabled={steps.length === 1} onClick={() => setSteps(steps.filter((s) => s.key !== key))}><Trash2 size={15} /></Button>
              </span>
            </li>
          ))}
        </ol>
        <Button onClick={() => setSteps([...steps, { key: Math.max(...steps.map((s) => s.key)) + 1, step: NEW_STEPS.click }])}><Plus size={15} />{t('Add step', 'Tambah langkah')}</Button>
        <p className="muted">{t('Text to type is stored in the database without extra encryption. Sign in by hand once instead; the profile remembers it.', 'Teks yang diketik disimpan di database tanpa enkripsi tambahan. Lebih aman masuk manual sekali saja, profil akan mengingatnya.')}</p>
      </fieldset>
      <div className="cols">
        <Field label={t('Repeat every (minutes)', 'Ulangi tiap (menit)')} hint={t('Empty means only by hand.', 'Kosong berarti hanya manual.')}>{(id, hint) => <input id={id} aria-describedby={hint} type="number" min={1} max={43200} value={minutes} onChange={(e) => setMinutes(e.target.value)} />}</Field>
        <Field label={t('Time limit (seconds)', 'Batas waktu (detik)')}>{(id) => <input id={id} type="number" min={5} max={3600} required value={form.timeout_s} onChange={(e) => setForm({ ...form, timeout_s: e.target.valueAsNumber || 0 })} />}</Field>
        <Field label={t('Retries after a failure', 'Percobaan ulang jika gagal')}>{(id) => <input id={id} type="number" min={0} max={10} required value={form.retry_limit} onChange={(e) => setForm({ ...form, retry_limit: e.target.valueAsNumber || 0 })} />}</Field>
      </div>
      {minutes && <Check checked={form.enabled} onChange={(on) => setForm({ ...form, enabled: on })} label={t('Schedule is active', 'Jadwal aktif')} />}
      <Check checked={form.headless} onChange={(on) => setForm({ ...form, headless: on })} label={t('Run without a visible window', 'Jalankan tanpa jendela')} />
    </FormDialog>
  );
}
