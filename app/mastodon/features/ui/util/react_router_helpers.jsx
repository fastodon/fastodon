import PropTypes from 'prop-types';
import { Component, useEffect, useRef } from 'react';

import { Routes, useLocation, useParams } from 'react-router';

import { parsePath } from 'history';

import StackTrace from 'stacktrace-js';

import { useAppHistory } from 'mastodon/components/router';
import { accountFromParam } from 'mastodon/utils/react_router';

import Bundle from '../components/bundle';
import { BundleColumnError } from '../components/bundle_column_error';
import { ColumnLoading } from '../components/column_loading';
import { forceSingleColumn, hasMultiColumnPath } from '@/mastodon/initial_state';

// Matches the column routes against the location without the advanced
// interface's `/deck` prefix, and gives that location to everything they render
export const WrappedSwitch = ({ children }) => {
  const location = useLocation();

  const decklessLocation = !forceSingleColumn && hasMultiColumnPath && location.pathname.startsWith('/deck')
    ? {...location, pathname: location.pathname.slice(5) || '/'}
    : location;

  return (
    <Routes location={decklessLocation}>
      {children}
    </Routes>
  );
};

WrappedSwitch.propTypes = {
  children: PropTypes.node,
};

// Replaces the location with `to` when it renders, and again whenever `to`
// changes, as react-router 5's <Redirect> did inside a <Switch>
export const Redirect = ({ to }) => {
  const history = useAppHistory();
  const { pathname, search, hash, state } = typeof to === 'string' ? parsePath(to) : to;
  const target = JSON.stringify({ pathname, search, hash, state });
  const done = useRef(null);

  useEffect(() => {
    if (done.current !== target) {
      done.current = target;
      history.replace(JSON.parse(target));
    }
  }, [history, target]);

  return null;
};

Redirect.propTypes = {
  to: PropTypes.oneOfType([PropTypes.string, PropTypes.object]).isRequired,
};

// Small Wrapper to extract the params from the route and pass
// them to the rendered component, together with the content to
// be rendered inside (the children)
class RouteContent extends Component {

  static propTypes = {
    component: PropTypes.func.isRequired,
    content: PropTypes.node,
    multiColumn: PropTypes.bool,
    componentParams: PropTypes.object,
    params: PropTypes.object.isRequired,
  };

  static defaultProps = {
    componentParams: {},
  };

  static getDerivedStateFromError () {
    return {
      hasError: true,
    };
  }

  state = {
    hasError: false,
    stacktrace: '',
  };

  componentDidCatch (error) {
    StackTrace.fromError(error).then(stackframes => {
      this.setState({ stacktrace: error.toString() + '\n' + stackframes.map(frame => frame.toString()).join('\n') });
    }).catch(err => {
      console.error(err);
    });
  }

  renderLoading = () => {
    const { multiColumn } = this.props;

    return <ColumnLoading multiColumn={multiColumn} />;
  };

  renderError = (props) => {
    return <BundleColumnError {...props} errorType='network' />;
  };

  render () {
    const { component, content, multiColumn, componentParams, params } = this.props;
    const { hasError, stacktrace } = this.state;

    if (hasError) {
      return (
        <BundleColumnError
          stacktrace={stacktrace}
          multiColumn={multiColumn}
          errorType='error'
        />
      );
    }

    return (
      <Bundle fetchComponent={component} loading={this.renderLoading} error={this.renderError}>
        {Component => <Component params={params} multiColumn={multiColumn} {...componentParams}>{content}</Component>}
      </Bundle>
    );
  }

}

export const WrappedRoute = (props) => {
  const params = useParams();

  return <RouteContent {...props} params={params.acct ? { ...params, acct: accountFromParam(params.acct) } : params} />;
};

WrappedRoute.propTypes = {
  component: PropTypes.func.isRequired,
  content: PropTypes.node,
  multiColumn: PropTypes.bool,
  componentParams: PropTypes.object,
};
