import { useI18n } from './i18n';
import type { CheckResult, Outcome } from './types';
import { Badge, type Tone } from './ui';

const TONES: Record<Outcome, Tone> = { pass: 'good', warning: 'warn', fail: 'bad', unknown: 'idle' };

/** Results with what was measured and what to do about it. */
export function Checks({ items }: { items: CheckResult[] }) {
  const { t, tr } = useI18n();
  const outcomes: Record<Outcome, string> = { pass: t('Pass', 'Sesuai'), warning: t('Warning', 'Peringatan'), fail: t('Fail', 'Gagal'), unknown: t('Unknown', 'Tidak diketahui') };
  return (
    <ul className="feed">
      {items.map((check) => (
        <li key={check.id}>
          <Badge tone={TONES[check.outcome]}>{outcomes[check.outcome]}</Badge>
          <p>{tr(check.detail)}
            {check.found && <small><code>{tr(check.found)}</code></small>}
            {check.recommendation && <small>{t('What to do:', 'Yang bisa dilakukan:')} {tr(check.recommendation)}</small>}
            {check.evidence.length > 0 && <small>{t('Based on:', 'Berdasarkan:')} {check.evidence.join(', ')}</small>}
          </p>
        </li>
      ))}
    </ul>
  );
}
