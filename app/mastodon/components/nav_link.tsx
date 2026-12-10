import classNames from 'classnames';
import {
  Link,
  NavLink as BaseNavLink,
  matchPath,
  useLocation,
  useResolvedPath,
} from 'react-router';
import type {
  Location,
  NavLinkProps as BaseNavLinkProps,
  PathMatch,
} from 'react-router';

export type NavLinkProps = BaseNavLinkProps & {
  /**
   * Decides whether the link is the current page, in place of the match of
   * its `to` against the location, which it is given, as react-router 5's
   * NavLink let a link decide.
   */
  isActive?: (match: PathMatch | null, location: Location) => boolean;
};

/** react-router's NavLink, taking an `isActive` too. */
export const NavLink: React.FC<NavLinkProps> = ({ isActive, ...props }) => {
  const location = useLocation();
  const { pathname } = useResolvedPath(props.to);

  if (!isActive) {
    return <BaseNavLink {...props} />;
  }

  const {
    end: _end,
    caseSensitive,
    className,
    style,
    children,
    'aria-current': ariaCurrent = 'page',
    ...linkProps
  } = props;
  const match = matchPath(
    { path: pathname, end: false, caseSensitive },
    location.pathname,
  );
  const active = isActive(match, location);
  const renderProps = {
    isActive: active,
    isPending: false,
    isTransitioning: false,
  };

  return (
    <Link
      {...linkProps}
      aria-current={active ? ariaCurrent : undefined}
      className={classNames(
        typeof className === 'function' ? className(renderProps) : className,
        { active },
      )}
      style={typeof style === 'function' ? style(renderProps) : style}
    >
      {typeof children === 'function' ? children(renderProps) : children}
    </Link>
  );
};
