import { IntlProvider } from 'react-intl';

import { render as rtlRender } from '@testing-library/react';
import type { RenderOptions } from '@testing-library/react';
import { createMemoryHistory } from 'history';

import { Router, createAppHistory } from '@/mastodon/components/router';
import { IdentityContext } from '@/mastodon/identity_context';

beforeAll(() => {
  global.requestIdleCallback = vi.fn((cb: IdleRequestCallback) => {
    // @ts-expect-error IdleRequestCallback expects an argument of type IdleDeadline,
    // but that doesn't exist in this environment.
    cb();
    return 0;
  });
});

function render(
  ui: React.ReactElement,
  {
    locale = 'en',
    signedIn = true,
    ...renderOptions
  }: RenderOptions & { locale?: string; signedIn?: boolean } = {},
) {
  const fakeIdentity = {
    signedIn: signedIn,
    accountId: '123',
    disabledAccountId: undefined,
    permissions: 0,
  };

  const history = createAppHistory(createMemoryHistory());

  const Wrapper = (props: { children: React.ReactNode }) => {
    return (
      <Router history={history}>
        <IntlProvider locale={locale}>
          <IdentityContext.Provider value={fakeIdentity}>
            {props.children}
          </IdentityContext.Provider>
        </IntlProvider>
      </Router>
    );
  };
  return rtlRender(ui, { wrapper: Wrapper, ...renderOptions });
}

// re-export everything
export * from '@testing-library/react';

// override render method
export { render };
