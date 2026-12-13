/** Theme fallback used by ferrigura, matching `Theme::from_name` (decision 0011). */
export function shippedTheme(theme: unknown): string {
  if (theme === 'redux-dark-color' || (typeof theme === 'string' && theme.endsWith('dark'))) {
    return 'redux-dark-color';
  }
  return 'redux-color';
}
