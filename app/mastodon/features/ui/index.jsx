import PropTypes from 'prop-types';
import { PureComponent } from 'react';

import { defineMessages } from 'react-intl';

import classNames from 'classnames';
import { Route, Routes, useParams } from 'react-router';

import { connect } from 'react-redux';

import { debounce } from 'lodash';

import { scrollRight } from '../../scroll';
import { focusApp, unfocusApp, changeLayout } from 'mastodon/actions/app';
import { synchronouslySubmitMarkers, submitMarkers, fetchMarkers } from 'mastodon/actions/markers';
import { fetchNotifications } from 'mastodon/actions/notification_groups';
import { INTRODUCTION_VERSION } from 'mastodon/actions/onboarding';
import { AlertsController } from 'mastodon/components/alerts_controller';
import { injectIntl } from '@/mastodon/components/intl';
import { Hotkeys } from 'mastodon/components/hotkeys';
import { HoverCardController } from 'mastodon/components/hover_card_controller';
import { PictureInPicture } from 'mastodon/features/picture_in_picture';
import { identityContextPropShape, withIdentity } from 'mastodon/identity_context';
import { layoutFromWindow, transientSingleColumn } from 'mastodon/is_mobile';
import { WithRouterPropTypes, withRouter } from 'mastodon/utils/react_router';
import { checkAnnualReport } from '@/mastodon/reducers/slices/annual_report';

import { uploadCompose } from '../../actions/compose';
import { clearHeight } from '../../actions/height_cache';
import { fetchServer, fetchServerTranslationLanguages } from '../../actions/server';
import { expandHomeTimeline } from '../../actions/timelines';
import { initialState, forceSingleColumn, me, owner, singleUserMode, trendsEnabled, landingPage, localLiveFeedAccess, disableHoverCards, domain } from '../../initial_state';

import { minimizeComposerToggle, openNewComposer } from '@/mastodon/reducers/slices/composer';

import { BundleColumnError } from './components/bundle_column_error';
import { UploadArea } from './components/upload_area';
import { HashtagMenuController } from './components/hashtag_menu_controller';
import { ColumnsArea } from './components/columns_area';
import LoadingBarContainer from './containers/loading_bar_container';
import ModalContainer from './containers/modal_container';
import {
  Compose,
  Status,
  KeyboardShortcuts,
  Firehose,
  AccountTimeline,
  AccountGallery,
  HomeTimeline,
  Followers,
  Following,
  Reblogs,
  Favourites,
  DirectTimeline,
  HashtagTimeline,
  Notifications,
  NotificationRequests,
  NotificationRequest,
  FollowRequests,
  FavouritedStatuses,
  BookmarkedStatuses,
  FollowedTags,
  LinkTimeline,
  ListTimeline,
  Lists,
  ListEdit,
  ListMembers,
  Collections,
  CollectionDetail,
  CollectionsEditor,
  Blocks,
  Mutes,
  Directory,
  OnboardingProfile,
  OnboardingFollows,
  Explore,
  Search,
  About,
  PrivacyPolicy,
  TermsOfService,
  AccountFeatured,
  AccountEdit,
  AccountEditFeaturedTags,
  Quotes,
} from './util/async-components';
import { ColumnsContextProvider } from './util/columns_context';
import { focusColumn, getFocusedItemIndex, focusItemSibling, focusFirstItem, getFocusedColumnIndex, focusFirstVisibleItemInColumn } from './util/focusUtils';
import { Redirect, WrappedSwitch, WrappedRoute } from './util/react_router_helpers';
import { CustomHomepage } from 'mastodon/features/custom_homepage';

// Dummy import, to make sure that <Status /> ends up in the application bundle.
// Without this it ends up in ~8 very commonly used bundles.
import '../../components/status';
import { getNavigationSkipLinkId, SkipLinks } from './components/skip_links';
import { FOCUS_TARGET } from '@/mastodon/components/navigation_focus_target';
import { openInlineSearch } from '@/mastodon/reducers/slices/navigation';

const messages = defineMessages({
  beforeUnload: { id: 'ui.beforeunload', defaultMessage: 'Your draft will be lost if you leave Mastodon.' },
});

const mapStateToProps = state => ({
  layout: state.getIn(['meta', 'layout']),
  isComposing: state.getIn(['compose', 'is_composing']),
  hasComposingContents: state.getIn(['compose', 'text']).trim().length !== 0 || state.getIn(['compose', 'media_attachments']).size > 0 || state.getIn(['compose', 'poll']) !== null || state.getIn(['compose', 'quoted_status_id']) !== null,
  canUploadMore:
    !state.getIn(['compose', 'media_attachments']).some(x => ['audio', 'video'].includes(x.get('type')))
    && state.getIn(['compose', 'media_attachments']).size < state.getIn(['server', 'server', 'item', 'configuration', 'statuses', 'max_media_attachments']),
  isUploadEnabled:
    state.getIn(['compose', 'isDragDisabled']) !== true,
  firstLaunch: state.getIn(['settings', 'introductionVersion'], 0) < INTRODUCTION_VERSION,
  newAccount: !state.getIn(['accounts', me, 'note']) && !state.getIn(['accounts', me, 'bot']) && state.getIn(['accounts', me, 'following_count'], 0) === 0 && state.getIn(['accounts', me, 'statuses_count'], 0) === 0,
  username: state.getIn(['accounts', me, 'username']),
});

// Profile paths start with `/@acct`, which react-router matches only as a
// whole segment, `/:acct`. That route ranks below every other, so it gets the
// paths none of them match, as the `/@:acct` routes, listed after them, did;
// and it renders a profile only for an `acct` starting with `@`.
const AccountRoutes = ({ content }) => {
  const { acct } = useParams();

  if (!acct?.startsWith('@')) {
    return <BundleColumnError />;
  }

  return (
    <Routes>
      <Route index element={<WrappedRoute component={AccountTimeline} content={content} />} />
      <Route path='featured/*' element={<WrappedRoute component={AccountFeatured} content={content} />} />
      <Route path='collections/*' element={<WrappedRoute key='collections-list' component={Collections} content={content} />} />
      <Route path='tagged/:tagged?' element={<WrappedRoute component={AccountTimeline} content={content} />} />
      <Route path='with_replies/*' element={<WrappedRoute component={AccountTimeline} content={content} componentParams={{ withReplies: true }} />} />
      <Route path='followers/*' element={<WrappedRoute component={Followers} content={content} />} />
      <Route path='following/*' element={<WrappedRoute component={Following} content={content} />} />
      <Route path='media/*' element={<WrappedRoute component={AccountGallery} content={content} />} />
      <Route path=':statusId' element={<WrappedRoute component={Status} content={content} />} />
      <Route path=':statusId/reblogs/*' element={<WrappedRoute component={Reblogs} content={content} />} />
      <Route path=':statusId/favourites/*' element={<WrappedRoute component={Favourites} content={content} />} />
      <Route path=':statusId/quotes/*' element={<WrappedRoute component={Quotes} content={content} />} />
      <Route path='*' element={<BundleColumnError />} />
    </Routes>
  );
};

AccountRoutes.propTypes = {
  content: PropTypes.node,
};

class SwitchingColumnsArea extends PureComponent {
  static propTypes = {
    identity: identityContextPropShape,
    children: PropTypes.node,
    location: PropTypes.object,
    singleColumn: PropTypes.bool,
    layout: PropTypes.string.isRequired,
    forceOnboarding: PropTypes.bool,
    minimalShell: PropTypes.bool,
  };

  componentDidMount () {
    document.body.classList.toggle('layout-single-column', this.props.singleColumn);
    document.body.classList.toggle('layout-multiple-columns', !this.props.singleColumn);
  }

  componentDidUpdate (prevProps) {
    if (![this.props.location.pathname, '/'].includes(prevProps.location.pathname)) {
      this.handleChildrenContentChange();
    }

    if (prevProps.singleColumn !== this.props.singleColumn) {
      document.body.classList.toggle('layout-single-column', this.props.singleColumn);
      document.body.classList.toggle('layout-multiple-columns', !this.props.singleColumn);
    }
  }

  handleChildrenContentChange() {
    const {preventMultiColumnAutoScroll} = this.props.location.state ?? {};

    if (!this.props.singleColumn && !preventMultiColumnAutoScroll) {
      const isRtlLayout = document.getElementsByTagName('body')[0]
        ?.classList.contains('rtl');
  	  const modifier = isRtlLayout ? -1 : 1;
      const scroller = this.node.querySelector('main');

  	  scrollRight(scroller, (scroller.scrollWidth - scroller.clientWidth) * modifier);
  	}
  }

  setRef = c => {
    if (c) {
      this.node = c;
    }
  };

  render () {
    const { children, singleColumn, forceOnboarding, minimalShell } = this.props;
    const { signedIn } = this.props.identity;
    const pathName = this.props.location.pathname;

    const defaultHomepage = singleColumn ? '/home' : '/';

    let rootRedirect;
    if (signedIn) {
      if (forceOnboarding) {
        rootRedirect = '/start';
      } else {
        rootRedirect = defaultHomepage;
      }
    } else if (singleUserMode && owner && initialState?.accounts[owner]) {
      rootRedirect = `/@${initialState.accounts[owner].username}`;
    } else if (trendsEnabled && landingPage === 'trends') {
      rootRedirect = '/explore';
    } else if (localLiveFeedAccess === 'public' && landingPage === 'local_feed') {
      rootRedirect = '/public/local';
    } else if (landingPage === 'overview') {
      rootRedirect = '/overview';
    } else {
      rootRedirect = '/about';
    }

    // Turns a pathname into a location object with a flag to disable the
    // automatic focusing of the page that happens for user-initiated navigations
    const redirectWithoutFocusing = (pathname) => ({
      pathname,
      state: {
        ...this.props.location.state,
        focusTarget: false,
      }
    });

    return (
      <ColumnsContextProvider multiColumn={!singleColumn}>
        <ColumnsArea ref={this.setRef} singleColumn={singleColumn} domain={domain} minimalShell={minimalShell}>
          <WrappedSwitch>
            <Route path='/' element={<Redirect to={redirectWithoutFocusing(rootRedirect)} />} />

            {(forceSingleColumn || transientSingleColumn) ? <Route path='/deck' element={<Redirect to={redirectWithoutFocusing('/home')} />} /> : null}
            {(forceSingleColumn || transientSingleColumn) && pathName.startsWith('/deck/') ? <Route path='/deck/*' element={<Redirect to={{...this.props.location, pathname: pathName.slice(5)}} />} /> : null}
            {/* Redirect old bookmarks (without /deck) with home-like routes to the advanced interface */}
            {!singleColumn && pathName === '/home' ? <Route path='/home' element={<Redirect to={redirectWithoutFocusing(defaultHomepage)} />} /> : null}
            <Route path='/getting-started' element={<Redirect to={redirectWithoutFocusing(defaultHomepage)} />} />

            <Route path='/keyboard-shortcuts/*' element={<WrappedRoute component={KeyboardShortcuts} content={children} />} />
            <Route path='/about/*' element={<WrappedRoute component={About} content={children} />} />
            <Route path='/privacy-policy/*' element={<WrappedRoute component={PrivacyPolicy} content={children} />} />
            <Route path='/terms-of-service/:date?/*' element={<WrappedRoute component={TermsOfService} content={children} />} />

            <Route path='/home/*' element={<WrappedRoute component={HomeTimeline} content={children} />} />
            <Route path='/timelines/home/*' element={<WrappedRoute component={HomeTimeline} content={children} />} />
            <Route path='/timelines/public' element={<Redirect to={redirectWithoutFocusing('/public')} />} />
            <Route path='/timelines/public/local' element={<Redirect to={redirectWithoutFocusing('/public/local')} />} />
            <Route path='/public' element={<WrappedRoute component={Firehose} componentParams={{ feedType: 'public' }} content={children} />} />
            <Route path='/public/local' element={<WrappedRoute component={Firehose} componentParams={{ feedType: 'community' }} content={children} />} />
            <Route path='/public/remote' element={<WrappedRoute component={Firehose} componentParams={{ feedType: 'public:remote' }} content={children} />} />
            <Route path='/conversations/*' element={<WrappedRoute component={DirectTimeline} content={children} />} />
            <Route path='/timelines/direct/*' element={<WrappedRoute component={DirectTimeline} content={children} />} />
            <Route path='/tags/:id/*' element={<WrappedRoute component={HashtagTimeline} content={children} />} />
            <Route path='/links/:url/*' element={<WrappedRoute component={LinkTimeline} content={children} />} />
            <Route path='/lists/new/*' element={<WrappedRoute component={ListEdit} content={children} />} />
            <Route path='/lists/:id/edit/*' element={<WrappedRoute component={ListEdit} content={children} />} />
            <Route path='/lists/:id/members/*' element={<WrappedRoute component={ListMembers} content={children} />} />
            <Route path='/lists/:id/*' element={<WrappedRoute component={ListTimeline} content={children} />} />
            <Route path='/notifications' element={<WrappedRoute component={Notifications} content={children} />} />
            <Route path='/notifications/requests' element={<WrappedRoute component={NotificationRequests} content={children} />} />
            <Route path='/notifications/requests/:id' element={<WrappedRoute component={NotificationRequest} content={children} />} />
            <Route path='/favourites/*' element={<WrappedRoute component={FavouritedStatuses} content={children} />} />

            <Route path='/bookmarks/*' element={<WrappedRoute component={BookmarkedStatuses} content={children} />} />

            <Route path='/start/profile' element={<WrappedRoute component={OnboardingProfile} content={children} />} />
            <Route path='/start' element={<WrappedRoute component={OnboardingFollows} content={children} />} />
            <Route path='/start/follows' element={<WrappedRoute component={OnboardingFollows} content={children} />} />
            <Route path='/directory/*' element={<WrappedRoute component={Directory} content={children} />} />
            <Route path='/explore/*' element={<WrappedRoute component={Explore} content={children} />} />
            <Route path='/search/*' element={<WrappedRoute component={Search} content={children} />} />
            <Route path='/publish/*' element={<WrappedRoute component={Compose} content={children} />} />
            <Route path='/statuses/new/*' element={<WrappedRoute component={Compose} content={children} />} />

            <Route path='/profile/edit/*' element={<WrappedRoute component={AccountEdit} content={children} />} />
            <Route path='/profile/featured_tags/*' element={<WrappedRoute component={AccountEditFeaturedTags} content={children} />} />

            <Route path='/accounts/:id' element={<WrappedRoute component={AccountTimeline} content={children} />} />
            <Route path='/accounts/:id/featured/*' element={<WrappedRoute component={AccountFeatured} content={children} />} />
            <Route path='/collections/new/*' element={<WrappedRoute key='collections-editor' component={CollectionsEditor} content={children} />} />
            <Route path='/collections/:id/edit/*' element={<WrappedRoute key='collections-editor' component={CollectionsEditor} content={children} />} />
            <Route path='/collections/:id/*' element={<WrappedRoute key='collections-detail' component={CollectionDetail} content={children} />} />
            <Route path='/accounts/:id/with_replies/*' element={<WrappedRoute component={AccountTimeline} content={children} componentParams={{ withReplies: true }} />} />
            <Route path='/accounts/:id/followers/*' element={<WrappedRoute component={Followers} content={children} />} />
            <Route path='/users/:acct/followers/*' element={<WrappedRoute component={Followers} content={children} />} />
            <Route path='/accounts/:id/following/*' element={<WrappedRoute component={Following} content={children} />} />
            <Route path='/users/:acct/following/*' element={<WrappedRoute component={Following} content={children} />} />
            <Route path='/accounts/:id/media/*' element={<WrappedRoute component={AccountGallery} content={children} />} />

            {/* Legacy routes, cannot be easily factored with other routes because they share a param name */}
            <Route path='/timelines/tag/:id/*' element={<WrappedRoute component={HashtagTimeline} content={children} />} />
            <Route path='/timelines/list/:id/*' element={<WrappedRoute component={ListTimeline} content={children} />} />
            <Route path='/statuses/:statusId' element={<WrappedRoute component={Status} content={children} />} />
            <Route path='/statuses/:statusId/reblogs/*' element={<WrappedRoute component={Reblogs} content={children} />} />
            <Route path='/statuses/:statusId/favourites/*' element={<WrappedRoute component={Favourites} content={children} />} />

            <Route path='/follow_requests/*' element={<WrappedRoute component={FollowRequests} content={children} />} />
            <Route path='/blocks/*' element={<WrappedRoute component={Blocks} content={children} />} />
            <Route path='/domain_blocks/*' element={<Redirect to='/blocks/domains' />} />
            <Route path='/followed_tags/*' element={<WrappedRoute component={FollowedTags} content={children} />} />
            <Route path='/mutes/*' element={<WrappedRoute component={Mutes} content={children} />} />
            <Route path='/lists/*' element={<WrappedRoute component={Lists} content={children} />} />

            <Route path='/overview/*' element={<CustomHomepage />} />
            {/* Profiles: `/@acct`, `/@acct/media` and the like; see AccountRoutes */}
            <Route path='/:acct/*' element={<AccountRoutes content={children} />} />
            <Route path='*' element={<BundleColumnError />} />

          </WrappedSwitch>
        </ColumnsArea>
      </ColumnsContextProvider>
    );
  }
}

class UI extends PureComponent {
  static propTypes = {
    identity: identityContextPropShape,
    dispatch: PropTypes.func.isRequired,
    children: PropTypes.node,
    isComposing: PropTypes.bool,
    hasComposingContents: PropTypes.bool,
    canUploadMore: PropTypes.bool,
    intl: PropTypes.object.isRequired,
    layout: PropTypes.string.isRequired,
    firstLaunch: PropTypes.bool,
    newAccount: PropTypes.bool,
    username: PropTypes.string,
    ...WithRouterPropTypes,
  };

  state = {
    draggingOver: false,
  };

  handleBeforeUnload = e => {
    const { intl, dispatch, isComposing, hasComposingContents } = this.props;

    dispatch(synchronouslySubmitMarkers());

    if (isComposing && hasComposingContents) {
      e.preventDefault();
      // Setting returnValue to any string causes confirmation dialog.
      // Many browsers no longer display this text to users,
      // but we set user-friendly message for other browsers, e.g. Edge.
      e.returnValue = intl.formatMessage(messages.beforeUnload);
    }
  };

  handleWindowFocus = () => {
    this.props.dispatch(focusApp());
    this.props.dispatch(submitMarkers({ immediate: true }));
  };

  handleWindowBlur = () => {
    this.props.dispatch(unfocusApp());
  };

  handleDragEnter = (e) => {
    if (!this.props.isUploadEnabled) {
      return;
    }
    e.preventDefault();

    if (!this.dragTargets) {
      this.dragTargets = [];
    }

    if (this.dragTargets.indexOf(e.target) === -1) {
      this.dragTargets.push(e.target);
    }

    if (e.dataTransfer && Array.from(e.dataTransfer.types).includes('Files') && this.props.canUploadMore && this.props.identity.signedIn) {
      this.setState({ draggingOver: true });
    }
  };

  handleDragOver = (e) => {
    if (!this.props.isUploadEnabled) {
      return;
    }
    if (this.dataTransferIsText(e.dataTransfer)) return;

    e.preventDefault();
    e.stopPropagation();

    try {
      e.dataTransfer.dropEffect = 'copy';
    } catch {
      // do nothing
    }

    return;
  };

  handleDrop = (e) => {
    if (!this.props.isUploadEnabled) {
      return;
    }
    if (this.dataTransferIsText(e.dataTransfer)) return;

    e.preventDefault();

    this.setState({ draggingOver: false });
    this.dragTargets = [];

    if (e.dataTransfer && e.dataTransfer.files.length >= 1 && this.props.canUploadMore && this.props.identity.signedIn) {
      this.props.dispatch(uploadCompose(e.dataTransfer.files));
    }
  };

  handleDragLeave = (e) => {
    e.preventDefault();
    e.stopPropagation();

    this.dragTargets = this.dragTargets.filter(el => el !== e.target && this.node.contains(el));

    if (this.dragTargets.length > 0) {
      return;
    }

    this.setState({ draggingOver: false });
  };

  dataTransferIsText = (dataTransfer) => {
    return (dataTransfer && Array.from(dataTransfer.types).filter((type) => type === 'text/plain').length === 1);
  };

  closeUploadModal = () => {
    this.setState({ draggingOver: false });
  };

  handleServiceWorkerPostMessage = ({ data }) => {
    if (data.type === 'navigate') {
      this.props.history.push(data.path);
    } else {
      console.warn('Unknown message type:', data.type);
    }
  };

  handleLayoutChange = debounce(() => {
    this.props.dispatch(clearHeight()); // The cached heights are no longer accurate, invalidate
  }, 500, {
    trailing: true,
  });

  handleResize = () => {
    const layout = layoutFromWindow();

    if (layout !== this.props.layout) {
      this.handleLayoutChange.cancel();
      this.props.dispatch(changeLayout({ layout }));
    } else {
      this.handleLayoutChange();
    }
  };

  handleDonate = () => {
    location.href = 'https://joinmastodon.org/sponsors#donate'
  }

  componentDidMount () {
    const { signedIn } = this.props.identity;

    window.addEventListener('focus', this.handleWindowFocus, false);
    window.addEventListener('blur', this.handleWindowBlur, false);
    window.addEventListener('beforeunload', this.handleBeforeUnload, false);
    window.addEventListener('resize', this.handleResize, { passive: true });

    document.addEventListener('dragenter', this.handleDragEnter, false);
    document.addEventListener('dragover', this.handleDragOver, false);
    document.addEventListener('drop', this.handleDrop, false);
    document.addEventListener('dragleave', this.handleDragLeave, false);

    if ('serviceWorker' in  navigator) {
      navigator.serviceWorker.addEventListener('message', this.handleServiceWorkerPostMessage);
    }

    if (signedIn) {
      this.props.dispatch(fetchMarkers());
      this.props.dispatch(expandHomeTimeline());
      this.props.dispatch(fetchNotifications());
      this.props.dispatch(fetchServerTranslationLanguages());
      this.props.dispatch(checkAnnualReport());

      setTimeout(() => this.props.dispatch(fetchServer()), 3000);
    }
  }

  componentWillUnmount () {
    window.removeEventListener('focus', this.handleWindowFocus);
    window.removeEventListener('blur', this.handleWindowBlur);
    window.removeEventListener('beforeunload', this.handleBeforeUnload);
    window.removeEventListener('resize', this.handleResize);

    document.removeEventListener('dragenter', this.handleDragEnter);
    document.removeEventListener('dragover', this.handleDragOver);
    document.removeEventListener('drop', this.handleDrop);
    document.removeEventListener('dragleave', this.handleDragLeave);
  }

  setRef = c => {
    this.node = c;
  };

  handleHotkeyToggleCompose = e => {
    e.preventDefault();
    this.props.dispatch(minimizeComposerToggle());
  };

  handleHotkeyStartNewPost = e => {
    e.preventDefault();
    this.props.dispatch(openNewComposer());
  };

  handleHotkeyNewMessage = (e) => {
    e.preventDefault();
    this.props.dispatch(openNewComposer({ type: 'message' }));
  }

  handleHotkeySearch = e => {
    e.preventDefault();

    const searchField = this.node.querySelector('[data-main-search="true"]');
    const isMiniNavVisible = this.node.querySelector('[data-mini-nav]')?.checkVisibility();

    if (searchField?.checkVisibility()) {
      searchField.focus();
    } else if (isMiniNavVisible) {
      this.props.dispatch(openInlineSearch());
    } else {
      this.props.history.push('/search', { focusTarget: FOCUS_TARGET.SEARCH });
    }
  };

  handleHotkeyFocusColumn = e => {
    focusColumn(e.key * 1);
  };

  handleHotkeyLoadMore = () => {
    document.querySelector('.load-more')?.focus();
  };

  handleMoveToTop = () => {
    focusFirstItem();
  };

  handleMoveUp = () => {
    const currentItemIndex = getFocusedItemIndex();
    if (currentItemIndex === -1) {
      return focusFirstVisibleItemInColumn(getFocusedColumnIndex());
    } else {
      return focusItemSibling(currentItemIndex, -1);
    }
  };

  handleMoveDown = () => {
    const currentItemIndex = getFocusedItemIndex();
    if (currentItemIndex === -1) {
      return focusFirstVisibleItemInColumn(getFocusedColumnIndex());
    } else {
      return focusItemSibling(currentItemIndex, 1);
    }
  };

  handleHotkeyBack = e => {
    e.preventDefault();

    const { history } = this.props;

    if (history.location?.state?.fromMastodon) {
      history.back();
    } else {
      history.push('/');
    }
  };

  handleHotkeyToggleHelp = () => {
    if (this.props.location.pathname === '/keyboard-shortcuts') {
      this.props.history.back();
    } else {
      this.props.history.push('/keyboard-shortcuts');
    }
  };

  handleHotkeyGoToHome = () => {
    this.props.history.push('/home');
  };

  handleHotkeyGoToExplore = () => {
    this.props.history.push('/explore');
  };

  handleHotkeyGoToNotifications = () => {
    this.props.history.push('/notifications');
  };

  handleHotkeyGoToLocal = () => {
    this.props.history.push('/public/local');
  };

  handleHotkeyGoToFederated = () => {
    this.props.history.push('/public');
  };

  handleHotkeyGoToDirect = () => {
    this.props.history.push('/conversations');
  };

  handleHotkeyGoToStart = () => {
    this.props.history.push('/getting-started');
    // Set focus to the navigation after a timeout
    // to allow for it to be displayed first
    setTimeout(() => {
      const navbarSkipTarget = document.querySelector(
        `#${getNavigationSkipLinkId()}`,
      );
      navbarSkipTarget?.focus();
    }, 0);
  };

  handleHotkeyGoToFavourites = () => {
    this.props.history.push('/favourites');
  };

  handleHotkeyGoToProfile = () => {
    this.props.history.push(`/@${this.props.username}`);
  };

  handleHotkeyGoToBlocked = () => {
    this.props.history.push('/blocks');
  };

  handleHotkeyGoToMuted = () => {
    this.props.history.push('/mutes');
  };

  handleHotkeyGoToRequests = () => {
    this.props.history.push('/follow_requests');
  };

  render () {
    const { draggingOver } = this.state;
    const { children, isComposing, location, layout, firstLaunch, newAccount } = this.props;

    const handlers = {
      help: this.handleHotkeyToggleHelp,
      new: this.handleHotkeyToggleCompose,
      search: this.handleHotkeySearch,
      forceNew: this.handleHotkeyStartNewPost,
      newMessage: this.handleHotkeyNewMessage,
      focusColumn: this.handleHotkeyFocusColumn,
      focusLoadMore: this.handleHotkeyLoadMore,
      moveDown: this.handleMoveDown,
      moveUp: this.handleMoveUp,
      moveToTop: this.handleMoveToTop,
      back: this.handleHotkeyBack,
      goToHome: this.handleHotkeyGoToHome,
      goToExplore: this.handleHotkeyGoToExplore,
      goToNotifications: this.handleHotkeyGoToNotifications,
      goToLocal: this.handleHotkeyGoToLocal,
      goToFederated: this.handleHotkeyGoToFederated,
      goToDirect: this.handleHotkeyGoToDirect,
      goToStart: this.handleHotkeyGoToStart,
      goToFavourites: this.handleHotkeyGoToFavourites,
      goToProfile: this.handleHotkeyGoToProfile,
      goToBlocked: this.handleHotkeyGoToBlocked,
      goToMuted: this.handleHotkeyGoToMuted,
      goToRequests: this.handleHotkeyGoToRequests,
      cheat: this.handleDonate,
    };

    const minimalShell = !this.props.identity.signedIn && landingPage === 'overview' && location.pathname.startsWith('/overview');

    return (
      <Hotkeys global handlers={handlers}>
        <div className={classNames('ui', { 'is-composing': isComposing })} ref={this.setRef}>
          {!minimalShell && <SkipLinks />}

          <SwitchingColumnsArea
            identity={this.props.identity}
            location={location}
            singleColumn={layout === 'mobile' || layout === 'single-column'}
            layout={layout}
            forceOnboarding={firstLaunch && newAccount}
            minimalShell={minimalShell}
          >
            {children}
          </SwitchingColumnsArea>

          {layout !== 'mobile' && <PictureInPicture />}
          <AlertsController />
          {!disableHoverCards && <HoverCardController />}
          <HashtagMenuController />
          <LoadingBarContainer className='loading-bar' />
          <ModalContainer />
          <UploadArea active={draggingOver} onClose={this.closeUploadModal} />
        </div>
      </Hotkeys>
    );
  }

}

export default connect(mapStateToProps)(injectIntl(withRouter(withIdentity(UI))));
