import type { PropsWithChildren } from 'react';
import type React from 'react';
import { createContext, useContext, useSyncExternalStore } from 'react';

import { Router as BaseRouter, useLocation } from 'react-router';
import type { Location, NavigationType } from 'react-router';

import { createBrowserHistory, parsePath } from 'history';
import type { History, Path } from 'history';

import { isDevelopment } from 'mastodon/utils/environment';

import { forceSingleColumn, hasMultiColumnPath } from '../initial_state';

import type { FocusTarget } from './navigation_focus_target';

interface MastodonLocationState {
  fromMastodon?: boolean;
  mastodonModalKey?: string;
  // Controls which element is focused after a navigation.
  // Set to `false` to prevent navigation focus.
  focusTarget?: FocusTarget;
  // Prevent the rightmost column in advanced UI from scrolling
  // into view on location changes
  preventMultiColumnAutoScroll?: string;
  // Used to track where a follow is coming from
  reference?: string;
  // Opens the share dialog on a collection's page after creating it
  newCollection?: boolean;
}

export type LocationState = MastodonLocationState | null | undefined;

export type MastodonLocation = Location<LocationState>;

/** A path, or a location that may carry its own state. */
export type MastodonLocationDescriptor =
  | string
  | (Partial<Path> & { state?: LocationState });

/**
 * The app's history: the `history` package's, with `push` and `replace`
 * taking a location's state inside it as well, adding the `/deck` prefix in
 * the advanced interface, and marking the entries the app made.
 */
export interface AppHistory {
  readonly action: History['action'];
  readonly location: MastodonLocation;
  createHref: History['createHref'];
  push: (to: MastodonLocationDescriptor, state?: LocationState) => void;
  replace: (to: MastodonLocationDescriptor, state?: LocationState) => void;
  go: History['go'];
  back: History['back'];
  forward: History['forward'];
  listen: History['listen'];
}

function normalizePath(
  to: MastodonLocationDescriptor,
  state?: LocationState,
): { path: Partial<Path>; state: LocationState } {
  const { state: ownState, ...path } =
    typeof to === 'string' ? { ...parsePath(to), state: undefined } : to;
  let nextState = ownState;

  if (ownState === undefined && state !== undefined) {
    nextState = state;
  } else if (ownState !== undefined && state !== undefined && isDevelopment()) {
    // eslint-disable-next-line no-console
    console.log(
      'You should avoid providing a 2nd state argument to push when the 1st argument is a location-like object that already has state; it is ignored',
    );
  }

  if (
    !forceSingleColumn &&
    hasMultiColumnPath &&
    path.pathname &&
    !path.pathname.startsWith('/deck')
  ) {
    path.pathname = `/deck${path.pathname}`;
  }

  return { path, state: nextState };
}

export function createAppHistory(history: History): AppHistory {
  return {
    get action() {
      return history.action;
    },
    get location() {
      return history.location as MastodonLocation;
    },
    createHref: (to) => history.createHref(to),
    go: (delta) => {
      history.go(delta);
    },
    back: () => {
      history.back();
    },
    forward: () => {
      history.forward();
    },
    listen: (listener) => history.listen(listener),
    push: (to, state) => {
      const next = normalizePath(to, state);

      history.push(next.path, { ...next.state, fromMastodon: true });
    },
    replace: (to, state) => {
      const next = normalizePath(to, state);

      if (!next.path.pathname) return;

      const fromMastodon = (history.location.state as LocationState)
        ?.fromMastodon;

      history.replace(
        next.path,
        fromMastodon ? { ...next.state, fromMastodon } : next.state,
      );
    },
  };
}

export const browserHistory = createAppHistory(createBrowserHistory());

const HistoryContext = createContext<AppHistory | null>(null);

/** The history of the nearest `Router`, or `null` outside one. */
export function useOptionalAppHistory() {
  return useContext(HistoryContext);
}

export function useAppHistory() {
  const history = useContext(HistoryContext);

  if (!history) {
    throw new Error('useAppHistory() may be used only inside a <Router>.');
  }

  return history;
}

export function useAppLocation(): MastodonLocation {
  return useLocation();
}

/**
 * Renders react-router's `Router` from an app history, the browser's unless
 * the props give another (tests pass a memory one). Location changes render
 * synchronously, as they did with react-router 5.
 */
export const Router: React.FC<PropsWithChildren<{ history?: AppHistory }>> = ({
  history = browserHistory,
  children,
}) => {
  const location = useSyncExternalStore(history.listen, () => history.location);

  return (
    <HistoryContext.Provider value={history}>
      <BaseRouter
        location={location}
        navigationType={history.action as NavigationType}
        navigator={history}
        useTransitions={false}
      >
        {children}
      </BaseRouter>
    </HistoryContext.Provider>
  );
};
