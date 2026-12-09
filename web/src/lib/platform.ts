interface NavigatorUAData {
  platform?: string;
}

function platformName(): string {
  if (typeof navigator === 'undefined') return '';
  const data = (navigator as Navigator & { userAgentData?: NavigatorUAData }).userAgentData;
  return data?.platform || navigator.platform || '';
}

/** Windows puts OK before Cancel; macOS and GNOME put Cancel first (like wxStdDialogButtonSizer). */
export const okFirst = /^win/i.test(platformName());

/** The primary shortcut modifier: Cmd on Apple platforms, Ctrl elsewhere. */
export const isApple = /mac|iphone|ipad/i.test(platformName());
