import PropTypes from 'prop-types';
import type React from 'react';

import { matchPath, useLocation } from 'react-router';

import hoistStatics from 'hoist-non-react-statics';

import {
  useAppHistory,
  useAppLocation,
  useOptionalAppHistory,
} from 'mastodon/components/router';
import type { AppHistory, MastodonLocation } from 'mastodon/components/router';

export const WithRouterPropTypes = {
  location: PropTypes.object.isRequired,
  history: PropTypes.object.isRequired,
};

export const WithOptionalRouterPropTypes = {
  history: PropTypes.object,
};

export interface RouterProps {
  location: MastodonLocation;
  history: AppHistory;
}

function wrap<Props>(
  name: string,
  Component: React.ComponentType<Props>,
  C: React.FC<Omit<Props, keyof RouterProps>>,
) {
  C.displayName = `${name}(${Component.displayName ?? Component.name})`;

  return hoistStatics(
    Object.assign(C, { WrappedComponent: Component }),
    Component,
  );
}

/** Gives a class component the `location` and `history` props that react-router 5's `withRouter` gave. */
export function withRouter<Props extends RouterProps>(
  Component: React.ComponentType<Props>,
) {
  return wrap('withRouter', Component, (props) => {
    const location = useAppLocation();
    const history = useAppHistory();

    return (
      <Component {...(props as Props)} location={location} history={history} />
    );
  });
}

/** Like `withRouter`, giving only `history`, and nothing outside a router. */
export function withOptionalRouter<Props extends Partial<RouterProps>>(
  Component: React.ComponentType<Props>,
) {
  return wrap('withRouter', Component, (props) => {
    const history = useOptionalAppHistory();

    return history ? (
      <Component {...(props as Props)} history={history} />
    ) : (
      <Component {...(props as Props)} />
    );
  });
}

/**
 * Whether the location's pathname matches any of the paths, from its start:
 * through its end when `exact`, else up to a `/`, as react-router 5's
 * `useRouteMatch` matched.
 */
export function useRouteMatches(
  paths: string | readonly string[],
  { exact = false }: { exact?: boolean } = {},
) {
  const { pathname } = useLocation();

  return (typeof paths === 'string' ? [paths] : paths).some(
    (path) => matchPath({ path, end: exact }, pathname) !== null,
  );
}

/**
 * Profile paths start with `/@acct`, which react-router 6 and later cannot
 * match as `/@:acct`: their routes match `/:acct` and check the `@`. This
 * gives the account without it, as the routes used to.
 */
export function accountFromParam(acct: string | undefined) {
  return acct?.startsWith('@') ? acct.slice(1) : acct;
}

/**
 * Given an array of paths, returns an array with those same paths
 * and their multi-column layout equivalents prefixed with `/deck`.
 */
export function includeMultiColumnPaths(paths: string[]) {
  return [...paths, ...paths.map((path) => `/deck${path}`)];
}
