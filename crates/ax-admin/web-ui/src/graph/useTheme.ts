import { useEffect, useState } from 'react';
import { currentGraphTheme, THEME_CHANGED, type GraphTheme } from './themes';

/** The admin theme; re-renders and fires THEME_CHANGED when `data-theme` changes. */
export function useTheme(): GraphTheme {
  const [theme, setTheme] = useState(currentGraphTheme);
  useEffect(() => {
    const root = document.documentElement;
    const obs = new MutationObserver(() => {
      const next = currentGraphTheme();
      setTheme((old) => (old.id === next.id ? old : next));
      window.dispatchEvent(new CustomEvent(THEME_CHANGED, { detail: { id: next.id } }));
    });
    obs.observe(root, { attributes: true, attributeFilter: ['data-theme', 'style'] });
    return () => obs.disconnect();
  }, []);
  return theme;
}
