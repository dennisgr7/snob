export const PAGES = ['/', '/download/', '/roadmap/', '/design-system/'] as const;
export const MISSING = '/this-page-does-not-exist/';
export const ALL_ROUTES = [...PAGES, MISSING] as const;
