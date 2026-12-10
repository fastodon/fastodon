import { matchPath, parsePath, useLocation } from 'react-router';
import type { To } from 'react-router';

export function useIsLinkActive(to?: To) {
  const location = useLocation();

  if (!to) {
    return false;
  }

  const path = (typeof to === 'string' ? parsePath(to) : to).pathname;

  return !!path && !!matchPath({ path, end: false }, location.pathname);
}
