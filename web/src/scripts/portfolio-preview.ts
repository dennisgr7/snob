const PORTFOLIO = 'https://dennisgr7.dev';

function framedByThePortfolio(): boolean {
  if (window.parent === window || !document.referrer) return false;
  try {
    return new URL(document.referrer).origin === PORTFOLIO;
  } catch {
    return false;
  }
}

type Theme = 'light' | 'dark';

const isTheme = (value: unknown): value is Theme => value === 'light' || value === 'dark';

function applyTheme(theme: unknown) {
  if (isTheme(theme)) document.documentElement.dataset.theme = theme;
}

if (framedByThePortfolio()) {
  applyTheme(new URLSearchParams(location.search).get('preview-theme'));
  window.addEventListener('message', (event) => {
    if (event.origin !== PORTFOLIO || event.source !== window.parent) return;
    if (event.data?.type === 'chesey:preview-theme') applyTheme(event.data.theme);
  });

  const ready = () => window.parent.postMessage({ type: 'chesey:preview-ready' }, PORTFOLIO);
  if (document.readyState === 'complete') ready();
  else window.addEventListener('load', ready, { once: true });
}
