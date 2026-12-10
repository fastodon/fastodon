import type { Record as ImmutableRecord } from 'immutable';

import type { Action, Reducer, ReducersMapObject } from 'redux';

/**
 * Combines the slice reducers into one whose state is an Immutable record with a key per slice,
 * as redux-immutable's `combineReducers` did; that package supports immutable 4 at most. Like its
 * types, the state is typed as the plain object of slices, so `state.meta` reads as before.
 */
export function combineReducers<S, T extends object>(
  reducers: ReducersMapObject<S, Action>,
  getDefaultState: ImmutableRecord.Factory<T>,
): Reducer<S> {
  const slices = Object.entries(reducers) as [keyof T, Reducer<unknown>][];

  const reducer = (
    inputState: ImmutableRecord<T> = getDefaultState(),
    action: Action,
  ) =>
    inputState.withMutations((state) => {
      for (const [name, sliceReducer] of slices) {
        const next = sliceReducer(state.get(name), action);
        if (next === undefined)
          throw new Error(
            `Reducer "${String(name)}" returned undefined when handling "${action.type}" action. To ignore an action, you must explicitly return the previous state.`,
          );
        state.set(name, next as T[keyof T]);
      }
    });

  return reducer as unknown as Reducer<S>;
}
