import { FormattedMessage } from 'react-intl';

import { Route, Routes } from 'react-router';

import { Column } from '@/mastodon/components/column';
import { ColumnHeader } from '@/mastodon/components/column_header';
import { TabLink, TabList } from '@/mastodon/components/tab_list';

import AccountBlocks from './accounts';
import DomainBlocks from './domains';

const Blocks: React.FC<{ multiColumn: boolean }> = ({ multiColumn }) => {
  return (
    <Column bindToDocument={!multiColumn}>
      <ColumnHeader
        withBackButton={multiColumn && 'auto'}
        title={
          <FormattedMessage id='column.blocked' defaultMessage='Blocked' />
        }
      />

      <TabList>
        <TabLink end to='/blocks'>
          <FormattedMessage
            id='column.blocked_accounts'
            defaultMessage='Blocked Accounts'
          />
        </TabLink>
        <TabLink end to='/blocks/domains'>
          <FormattedMessage
            id='column.domain_blocks'
            defaultMessage='Blocked Domains'
          />
        </TabLink>
      </TabList>

      <Routes>
        <Route index element={<AccountBlocks multiColumn={multiColumn} />} />
        <Route
          path='domains'
          element={<DomainBlocks multiColumn={multiColumn} />}
        />
      </Routes>
    </Column>
  );
};

// eslint-disable-next-line import/no-default-export
export default Blocks;
