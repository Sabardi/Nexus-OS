import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { translateServerText } from './serverText';

export type Lang = 'id' | 'en';

interface I18n {
  lang: Lang;
  setLang: (lang: Lang) => void;
  /** Pick the text for the current language. */
  t: (en: string, id: string) => string;
  /** Translate a message that came from the server. */
  tr: (message: string) => string;
}

const Context = createContext<I18n | null>(null);
const KEY = 'nexus-language';

export function I18nProvider({ children }: { children: ReactNode }) {
  const [lang, setLang] = useState<Lang>(() => {
    const saved = localStorage.getItem(KEY);
    if (saved === 'id' || saved === 'en') return saved;
    return navigator.languages.some((tag) => tag.toLowerCase().startsWith('id')) ? 'id' : 'en';
  });
  useEffect(() => {
    localStorage.setItem(KEY, lang);
    document.documentElement.lang = lang;
  }, [lang]);
  const value = useMemo<I18n>(
    () => ({
      lang,
      setLang,
      t: (en, id) => (lang === 'id' ? id : en),
      tr: (message) => (lang === 'id' ? translateServerText(message) : message),
    }),
    [lang],
  );
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useI18n(): I18n {
  const value = useContext(Context);
  if (!value) throw new Error('I18nProvider is missing');
  return value;
}
