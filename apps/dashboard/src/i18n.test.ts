import { expect, test } from 'vitest';
import { ago, bytes, csv } from './format';
import { translateServerText } from './serverText';

test('server messages are translated, unknown ones pass through', () => {
  expect(translateServerText('please sign in')).toBe('Silakan masuk');
  expect(translateServerText('Proxy vps is not running')).toBe('Proxy "vps" tidak berjalan');
  expect(
    translateServerText('not started, because the policy requires a working proxy: proxy vps is unreachable: Connection refused (os error 111)'),
  ).toBe('Tidak dijalankan, karena kebijakan mewajibkan proxy yang berfungsi: proxy "vps" tidak bisa dihubungi');
  expect(translateServerText('port 3389 is reserved for management access such as RDP or SSH')).toContain('Port 3389 dilindungi');
  expect(translateServerText('something new')).toBe('something new');
});

test('sizes and times are readable', () => {
  expect(bytes(0)).toBe('0 B');
  expect(bytes(1536)).toBe('1.5 KB');
  expect(bytes(5 * 1024 ** 3)).toBe('5.0 GB');
  const now = Date.parse('2026-01-01T12:00:00Z');
  expect(ago(null, 'id', now)).toBe('belum pernah');
  expect(ago('2026-01-01T11:58:00Z', 'en', now)).toBe('2 minutes ago');
  expect(ago('2026-01-01T11:59:50Z', 'id', now)).toBe('baru saja');
});

test('tables are safe to open in a spreadsheet', () => {
  expect(csv([['a', 'say "hi"'], ['=1+1', -5], [{ width: 1 }, null]])).toBe('"a","say ""hi"""\r\n"\'=1+1","-5"\r\n"{""width"":1}",""');
});
