import { useState, type PointerEvent } from 'react';

const WIDTH = 480;
const HEIGHT = 96;

/** One measure over time, from 0 to 100 percent, with a readout on hover. */
export function PercentChart({ label, points, empty }: { label: string; points: { at: string; value: number }[]; empty: string }) {
  const [hover, setHover] = useState<number | null>(null);
  if (points.length < 2) return <p className="chart-empty muted">{empty}</p>;
  const x = (index: number) => (index / (points.length - 1)) * WIDTH;
  const y = (value: number) => HEIGHT - (Math.min(100, value) / 100) * HEIGHT;
  const line = points.map((point, index) => `${index ? 'L' : 'M'}${x(index).toFixed(1)},${y(point.value).toFixed(1)}`).join('');
  const shown = hover === null ? null : points[Math.min(hover, points.length - 1)];
  const time = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  function move(event: PointerEvent<SVGSVGElement>) {
    const box = event.currentTarget.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    setHover(Math.round(ratio * (points.length - 1)));
  }
  return (
    <figure className="chart">
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" role="img"
        aria-label={`${label}: ${Math.round(points.at(-1)!.value)}%`} onPointerMove={move} onPointerLeave={() => setHover(null)}>
        {[0, 50, 100].map((mark) => <line key={mark} className="grid" x1={0} x2={WIDTH} y1={y(mark)} y2={y(mark)} />)}
        <path className="area" d={`${line}L${WIDTH},${HEIGHT}L0,${HEIGHT}Z`} />
        <path className="line" d={line} />
        {shown && <line className="cross" x1={x(hover!)} x2={x(hover!)} y1={0} y2={HEIGHT} />}
      </svg>
      <figcaption>
        {shown ? <><b>{shown.value.toFixed(0)}%</b> {time(shown.at)}</> : <>{time(points[0]!.at)}<span>{time(points.at(-1)!.at)}</span></>}
      </figcaption>
    </figure>
  );
}
