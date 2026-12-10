import { Map as ImmutableMap, List as ImmutableList } from 'immutable';

import { STORE_HYDRATE } from '../actions/store';

// Typed as immutable 4 inferred it, not as a fixed-key MapOf: hydration merges in the server's.
/** @type {ImmutableMap<string, ImmutableList<string>>} */
const initialState = ImmutableMap({
  accept_content_types: ImmutableList(),
});

export default function meta(state = initialState, action) {
  switch(action.type) {
  case STORE_HYDRATE:
    return state.merge(action.state.get('media_attachments'));
  default:
    return state;
  }
}
