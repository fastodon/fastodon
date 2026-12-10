use mastodon::vendor::ruby_string::is_blank;
use std::process::ExitCode;

use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};
use mastodon::app::chewy::Index;
use mastodon::config::chewy::Elasticsearch;
use mastodon::config::database::{self, DbConfig, Role};
use mastodon::config::RailsEnv;
use mastodon::support::mastodon::cli::{
    accounts, cache, canonical_email_blocks, domains, email_domain_blocks, emoji, federation,
    feeds, ip_blocks, maintenance, media, preview_cards, search, settings, statuses, upgrade,
};

#[derive(Parser)]
#[command(name = "tootctl", arg_required_else_help = true)]
struct Cli {
    #[arg(short = 'v', long, help = "Show version")]
    version: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Manage accounts")]
    Accounts(Accounts),
    #[command(about = "Manage cache")]
    Cache(Cache),
    #[command(
        name = "canonical_email_blocks",
        about = "Manage canonical e-mail blocks"
    )]
    CanonicalEmailBlocks(CanonicalEmailBlocks),
    #[command(about = "Manage account domains")]
    Domains(Domains),
    #[command(name = "email_domain_blocks", about = "Manage e-mail domain blocks")]
    EmailDomainBlocks(EmailDomainBlocks),
    #[command(about = "Manage custom emoji")]
    Emoji(Emoji),
    #[command(about = "Manage feeds")]
    Feeds(Feeds),
    #[command(name = "ip_blocks", about = "Manage IP blocks")]
    IpBlocks(IpBlocks),
    #[command(about = "Manage media files")]
    Media(Media),
    #[command(about = "Various maintenance utilities")]
    Maintenance(Maintenance),
    #[command(name = "preview_cards", about = "Manage preview cards")]
    PreviewCards(PreviewCards),
    #[command(about = "Manage the search engine")]
    Search(Search),
    #[command(about = "Manage dynamic settings")]
    Settings(Settings),
    #[command(about = "Manage statuses")]
    Statuses(Statuses),
    #[command(about = "Various version upgrade utilities")]
    Upgrade(Upgrade),
    #[command(
        name = "self-destruct",
        about = "Erase the server from the federation",
        long_about = "Erase the server from the federation by broadcasting account delete\nactivities to all known other servers. This allows a \"clean exit\" from\nrunning a Mastodon server, as it leaves next to no cache behind on\nother servers.\n\nThis command is always interactive and requires confirmation twice.\n\nNo local data is actually deleted, because emptying the\ndatabase or removing files is much faster through other, external\nmeans, such as e.g. deleting the entire VPS. However, because other\nservers will delete data about local users, but no local data will be\nupdated (such as e.g. followers), there will be a state mismatch\nthat will lead to glitches and issues if you then continue to run and use\nthe server.\n\nSo either you know exactly what you are doing, or you are starting\nfrom a blank slate afterwards by manually clearing out all the local\ndata!"
    )]
    SelfDestruct,
}

#[derive(Args)]
struct Accounts {
    #[command(subcommand)]
    command: AccountsCommand,
}

#[derive(Args)]
struct Maintenance {
    #[command(subcommand)]
    command: MaintenanceCommand,
}

#[derive(Subcommand)]
enum MaintenanceCommand {
    #[command(
        about = "Fix duplicates in database and rebuild indexes",
        long_about = "Delete or merge duplicate accounts, statuses, emojis, and other records, then rebuild indexes.\n\nThis is useful when database indexes have been corrupted, including by operating-system locale data changes.\n\nMastodon must be stopped before this potentially destructive and long-running command is used."
    )]
    FixDuplicates,
}

#[derive(Subcommand)]
enum AccountsCommand {
    #[command(
        about = "Generate and broadcast new keys",
        long_about = "Generate and broadcast new RSA keys as part of security maintenance.\n\nWith the --all option, all local accounts will be subject to the rotation. Otherwise, only the account specified by USERNAME will be processed."
    )]
    Rotate(AccountsRotate),
    #[command(
        about = "Create a new user account",
        long_about = "Create a new user account with USERNAME and the e-mail address provided with --email.\n\n--confirmed skips the confirmation e-mail and activates the account immediately. --role supplies a role. --reattach attaches the new user to an old account with the chosen username; --force deletes a user still attached to that account. --approve approves the account."
    )]
    Create(AccountsCreate),
    #[command(
        about = "Modify a user account",
        long_about = "Modify a user account.\n\n--role updates the user's role and --remove-role demotes the user to a normal user. --email updates the e-mail address and --confirm confirms it. --disable locks the user out and --enable reverses that. --approve approves a pending account. --disable-2fa removes two-factor authentication. --disable-sign-in-token spares an account inactive for a long time the e-mailed security code at sign-in, for up to 96 hours. --reset-password replaces the password and prints the generated replacement."
    )]
    Modify(AccountsModify),
    #[command(
        about = "Delete a user",
        long_about = "Remove a user account with USERNAME.\n\nWith --email, select the user by e-mail address instead of username."
    )]
    Delete(AccountsDelete),
    #[command(
        about = "Merge two remote accounts into one",
        long_about = "Merge two remote accounts specified by username@domain. TO is kept and FROM is removed. This is primarily intended to fix duplicates caused by remote servers changing domain.\n\nBy default both accounts must have the same public key. Use --force to override this check."
    )]
    Merge(AccountsMerge),
    #[command(
        about = "Request a backup for a user",
        long_about = "Request a new backup for the account with USERNAME.\n\nThe backup is created asynchronously and the user receives an e-mail containing a link when it is ready."
    )]
    Backup(AccountsUsername),
    #[command(
        about = "Remove remote accounts that no longer exist",
        long_about = "Query remote accounts to determine whether they still exist on their origin server and remove accounts that do not.\n\nAccounts with confirmed activity during the last week are excluded."
    )]
    Cull(AccountsCull),
    #[command(
        about = "Fetch remote user data and files",
        long_about = "Fetch remote user data and files for one or more accounts.\n\n--all processes every remote account. --domain narrows processing to one domain. Otherwise, provide space-separated account names."
    )]
    Refresh(AccountsRefresh),
    #[command(about = "Make all local accounts follow account specified by USERNAME")]
    Follow(AccountsConcurrentUsername),
    #[command(about = "Make all local accounts unfollow account specified by ACCT")]
    Unfollow(AccountsConcurrentUsername),
    #[command(
        about = "Reset all follows and/or followers for a user",
        long_about = "Reset follows and/or followers for USERNAME.\n\n--follows unfollows everyone and then restores the follows a new account would receive. --followers removes all followers."
    )]
    ResetRelationships(AccountsResetRelationships),
    #[command(
        about = "Approve pending accounts",
        long_about = "Approve pending accounts: all with --all, the oldest number with --number, or one account identified by USERNAME."
    )]
    Approve(AccountsApprove),
    #[command(
        about = "Prune remote accounts that never interacted with local users",
        long_about = "Prune remote accounts that follow no local accounts, are not followed locally, have no locally stored statuses, have not been mentioned, have not favourited local posts, and are not muted or blocked locally."
    )]
    Prune(AccountsPrune),
    #[command(
        about = "Migrate a local user to another account",
        long_about = "--replay repeats the last migration in case remote servers did not process its Move activity. --target specifies a new account to migrate to. --force permits a migration when the account currently redirects elsewhere."
    )]
    Migrate(AccountsMigrate),
}

#[derive(Args)]
struct AccountsRotate {
    username: Option<String>,
    #[arg(long)]
    all: bool,
}

#[derive(Args)]
struct AccountsCreate {
    username: String,
    #[arg(long)]
    email: String,
    #[arg(long)]
    confirmed: bool,
    #[arg(long)]
    role: Option<String>,
    #[arg(long)]
    reattach: bool,
    #[arg(long)]
    force: bool,
    #[arg(long)]
    approve: bool,
}

#[derive(Args)]
struct AccountsModify {
    username: String,
    #[arg(long)]
    role: Option<String>,
    #[arg(long)]
    remove_role: bool,
    #[arg(long)]
    email: Option<String>,
    #[arg(long)]
    confirm: bool,
    #[arg(long)]
    enable: bool,
    #[arg(long)]
    disable: bool,
    #[arg(long)]
    disable_2fa: bool,
    // Upstream also documents `--enable-sign-in-token` and reads `options[:enable_sign_in_token]`,
    // but never declares the option, so Thor never sets it.
    #[arg(long)]
    disable_sign_in_token: bool,
    #[arg(long)]
    approve: bool,
    #[arg(long)]
    reset_password: bool,
}

#[derive(Args)]
struct AccountsDelete {
    username: Option<String>,
    #[arg(long)]
    email: Option<String>,
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args)]
struct AccountsMerge {
    from: String,
    to: String,
    #[arg(short = 'f', long)]
    force: bool,
}

#[derive(Args)]
struct AccountsUsername {
    username: String,
}

#[derive(Args)]
struct AccountsCull {
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(long)]
    dry_run: bool,
    domains: Vec<String>,
}

#[derive(Args)]
struct AccountsRefresh {
    #[arg(long)]
    all: bool,
    #[arg(long)]
    domain: Option<String>,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'v', long)]
    verbose: bool,
    #[arg(long)]
    dry_run: bool,
    usernames: Vec<String>,
}

#[derive(Args)]
struct AccountsConcurrentUsername {
    username: String,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'v', long)]
    verbose: bool,
}

#[derive(Args)]
struct AccountsResetRelationships {
    username: String,
    #[arg(long)]
    follows: bool,
    #[arg(long)]
    followers: bool,
}

#[derive(Args)]
struct AccountsApprove {
    username: Option<String>,
    #[arg(short = 'n', long, allow_hyphen_values = true)]
    number: Option<i64>,
    #[arg(long)]
    all: bool,
}

#[derive(Args)]
struct AccountsPrune {
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args)]
struct AccountsMigrate {
    username: String,
    #[arg(long)]
    force: bool,
    #[arg(long)]
    replay: bool,
    #[arg(long)]
    target: Option<String>,
}

#[derive(Args)]
struct Cache {
    #[command(subcommand)]
    command: CacheCommand,
}

#[derive(Subcommand)]
enum CacheCommand {
    #[command(about = "Clear out the cache storage")]
    Clear,
    #[command(
        about = "Update hard-cached counters",
        long_about = "Update hard-cached counters of TYPE by counting referenced\nrecords from scratch. TYPE can be \"accounts\" or \"statuses\".\n\nIt may take a very long time to finish, depending on the\nsize of the database."
    )]
    Recount(CacheRecount),
}

#[derive(Args)]
struct CacheRecount {
    kind: String,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'v', long)]
    verbose: bool,
}

#[derive(Args)]
struct CanonicalEmailBlocks {
    #[command(subcommand)]
    command: CanonicalEmailBlocksCommand,
}

#[derive(Subcommand)]
enum CanonicalEmailBlocksCommand {
    #[command(
        about = "Find a given e-mail address in the canonical e-mail blocks",
        long_about = "When suspending a local user, a hash of a \"canonical\" version of their e-mail\naddress is stored to prevent them from signing up again.\n\nThis command can be used to find whether a known email address is blocked."
    )]
    Find(Email),
    #[command(
        about = "Remove a canonical e-mail block",
        long_about = "When suspending a local user, a hash of a \"canonical\" version of their e-mail\naddress is stored to prevent them from signing up again.\n\nThis command allows removing a canonical email block."
    )]
    Remove(Email),
}

#[derive(Args)]
struct Email {
    email: String,
}

#[derive(Args)]
struct EmailDomainBlocks {
    #[command(subcommand)]
    command: EmailDomainBlocksCommand,
}

#[derive(Args)]
struct Domains {
    #[command(subcommand)]
    command: DomainsCommand,
}

#[derive(Subcommand)]
enum DomainsCommand {
    #[command(
        about = "Remove accounts from a DOMAIN without a trace",
        long_about = "Remove all accounts from a given DOMAIN without leaving behind any
records. Unlike a suspension, if the DOMAIN still exists in the wild,
it means the accounts could return if they are resolved again.

When the --limited-federation-mode option is given, instead of purging accounts
from a single domain, all accounts from domains that have not been explicitly allowed
are removed from the database.

When the --by-uri option is given, DOMAIN is used to match the domain part of actor
URIs rather than the domain part of the webfinger handle. For instance, an account
that has the handle `foo@bar.com` but whose profile is at the URL
`https://mastodon-bar.com/users/foo`, would be purged by either
`tootctl domains purge bar.com` or `tootctl domains purge --by-uri mastodon-bar.com`.

When the --include-subdomains option is given, not only DOMAIN is deleted, but all
subdomains as well. Note that this may be considerably slower.

When the --purge-domain-blocks option is given, also purge matching domain blocks."
    )]
    Purge(DomainsPurge),
    #[command(
        about = "Crawl all known peers, optionally beginning at START",
        long_about = "Crawl the fediverse by using the Mastodon REST API endpoints that expose
all known peers, and collect statistics from those peers, as long as those
peers support those API endpoints. When no START is given, the command uses
this server's own database of known peers to seed the crawl.

The --concurrency (-c) option controls the number of threads performing HTTP
requests at the same time. More threads means the crawl may complete faster.

The --format (-f) option controls how the data is displayed at the end. By
default (`summary`), a summary of the statistics is returned. The other options
are `domains`, which returns a newline-delimited list of all discovered peers,
and `json`, which dumps all the aggregated data raw.

The --exclude-suspended (-x) option means that domains that are suspended
instance-wide do not appear in the output and are not included in summaries.
This also excludes subdomains of any of those domains."
    )]
    Crawl(DomainsCrawl),
}

#[derive(Args)]
struct DomainsPurge {
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'v', long)]
    verbose: bool,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    limited_federation_mode: bool,
    #[arg(long)]
    by_uri: bool,
    #[arg(long)]
    include_subdomains: bool,
    #[arg(long)]
    purge_domain_blocks: bool,
    #[arg(value_name = "DOMAIN")]
    domains: Vec<String>,
}

#[derive(Args)]
struct DomainsCrawl {
    start: Option<String>,
    #[arg(short = 'c', long, default_value_t = 50, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'f', long, value_enum, default_value_t = domains::CrawlFormat::Summary)]
    format: domains::CrawlFormat,
    #[arg(short = 'x', long)]
    exclude_suspended: bool,
}

#[derive(Subcommand)]
enum EmailDomainBlocksCommand {
    #[command(
        about = "List blocked e-mail domains",
        long_about = "By default this command lists all domains in the email domain block list\nand their associated MX records (if included).\n\nIf the --only-blocked option is provided, this command will list only email\ndomains that are fully blocked from signup.\n\nIf the --only-with-approval option is provided, this command will list only\nemail domains that are allowed to be used but require manual approval.\n\nThe --only-blocked and --only-with-approval options are mutually exclusive."
    )]
    List(EmailDomainBlocksList),
    #[command(
        about = "Block e-mail domain(s)",
        long_about = "Blocking an e-mail domain prevents users from signing up\nwith e-mail addresses from that domain. You can provide one or\nmultiple domains to the command.\n\nWhen the --with-dns-records option is given, an attempt to resolve the\ngiven domains' MX records will be made and the results will also be blocked.\nThis can be helpful if you are blocking an e-mail server that has many\ndifferent domains pointing to it as it allows you to essentially block\nit at the root.\n\nWhen the --allow-with-approval option is set, the email domains provided will\nhave to be manually approved for signup."
    )]
    Add(EmailDomainBlocksAdd),
    #[command(about = "Remove e-mail domain blocks")]
    Remove(EmailDomainBlocksRemove),
}

#[derive(Args)]
struct EmailDomainBlocksList {
    #[arg(long)]
    only_blocked: bool,
    #[arg(long)]
    only_with_approval: bool,
}

#[derive(Args)]
struct EmailDomainBlocksAdd {
    #[arg(long)]
    with_dns_records: bool,
    #[arg(long)]
    allow_with_approval: bool,
    #[arg(value_name = "DOMAIN")]
    domains: Vec<String>,
}

#[derive(Args)]
struct EmailDomainBlocksRemove {
    #[arg(value_name = "DOMAIN")]
    domains: Vec<String>,
}

#[derive(Args)]
struct Emoji {
    #[command(subcommand)]
    command: EmojiCommand,
}

#[derive(Subcommand)]
enum EmojiCommand {
    #[command(
        about = "Import emoji from a TAR GZIP archive at PATH",
        long_about = "Imports custom emoji from a TAR GZIP archive specified by PATH.\n\nExisting emoji will be skipped unless the --overwrite option\nis provided, in which case they will be overwritten.\n\nYou can specify a --category under which the emojis will be\ngrouped together.\n\nWith the --prefix option, a prefix can be added to all\ngenerated shortcodes. Likewise, the --suffix option controls\nthe suffix of all shortcodes.\n\nWith the --unlisted option, the processed emoji will not be\nvisible in the emoji picker (but still usable via other means)"
    )]
    Import(EmojiImport),
    #[command(
        about = "Export emoji to a TAR GZIP archive at PATH",
        long_about = "Exports custom emoji to 'export.tar.gz' at PATH.\n\nThe --category option dumps only the specified category.\nIf this option is not specified, all emoji will be exported.\n\nThe --overwrite option will overwrite an existing archive."
    )]
    Export(EmojiExport),
    #[command(
        about = "Remove all custom emoji",
        long_about = "Removes all custom emoji.\n\nWith the --remote-only option, only remote emoji will be deleted.\n\nWith the --suspended-only option, only emoji from suspended servers will be deleted."
    )]
    Purge(EmojiPurge),
}

#[derive(Args)]
struct EmojiImport {
    path: std::path::PathBuf,
    #[arg(long)]
    prefix: Option<String>,
    #[arg(long)]
    suffix: Option<String>,
    #[arg(long)]
    overwrite: bool,
    #[arg(long)]
    unlisted: bool,
    #[arg(long)]
    category: Option<String>,
}

#[derive(Args)]
struct EmojiExport {
    path: std::path::PathBuf,
    #[arg(long)]
    category: Option<String>,
    #[arg(long)]
    overwrite: bool,
}

#[derive(Args)]
struct EmojiPurge {
    #[arg(long)]
    remote_only: bool,
    #[arg(long)]
    suspended_only: bool,
}

#[derive(Args)]
struct Feeds {
    #[command(subcommand)]
    command: FeedsCommand,
}

#[derive(Subcommand)]
enum FeedsCommand {
    #[command(
        about = "Build home and list feeds for one or all users",
        long_about = "Build home and list feeds that are stored in Redis from the database.\n\nWith the --skip-filled-timelines, timelines which contain more than half\nthe maximum number of posts will be skipped.\n\nWith the --all option, all active users will be processed.\nOtherwise, a single user specified by USERNAME."
    )]
    Build(FeedsBuild),
    #[command(about = "Remove all home and list feeds from Redis")]
    Clear,
    #[command(
        about = "Remove home feeds of inactive users from Redis",
        long_about = "Running this task should not be needed in most cases, as Mastodon will\nautomatically clean up feeds from inactive accounts every day.\n\nHowever, this task is more aggressive in order to clean up feeds that\nmay have been missed because of bugs or database mishaps."
    )]
    Vacuum,
}

#[derive(Args)]
struct FeedsBuild {
    username: Option<String>,
    #[arg(long)]
    all: bool,
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'v', long)]
    verbose: bool,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    skip_filled_timelines: Option<String>,
}

#[derive(Args)]
struct IpBlocks {
    #[command(subcommand)]
    command: IpBlocksCommand,
}

#[derive(Subcommand)]
enum IpBlocksCommand {
    #[command(
        about = "Add one or more IP blocks",
        long_about = "Add one or more IP blocks. You can use CIDR syntax to\nblock IP ranges. You must specify --severity of the block. All\noptions will be copied for each IP block you create in one command.\n\nYou can add a --comment. If an IP block already exists for one of\nthe provided IPs, it will be skipped unless you use the --force\noption to overwrite it."
    )]
    Add(IpBlocksAdd),
    #[command(
        about = "Remove one or more IP blocks",
        long_about = "Remove one or more IP blocks. Normally, only exact matches are removed. If\nyou want to ensure that all of the given IP addresses are unblocked, you\ncan use --force which will also remove any blocks for IP ranges that would\ncover the given IP(s)."
    )]
    Remove(IpBlocksRemove),
    #[command(
        about = "Export blocked IPs",
        long_about = "Export blocked IPs. Different formats are supported for usage with other\ntools. Only blocks with no_access severity are returned."
    )]
    Export(IpBlocksExport),
}

#[derive(Args)]
struct IpBlocksAdd {
    #[arg(long, required = true)]
    severity: IpBlockSeverity,
    #[arg(short = 'c', long)]
    comment: Option<String>,
    #[arg(short = 'd', long, allow_hyphen_values = true)]
    duration: Option<f64>,
    #[arg(short = 'f', long)]
    force: bool,
    #[arg(value_name = "IP")]
    addresses: Vec<String>,
}

#[derive(Args)]
struct IpBlocksRemove {
    #[arg(short = 'f', long)]
    force: bool,
    #[arg(value_name = "IP")]
    addresses: Vec<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum IpBlocksExportFormat {
    Plain,
    Nginx,
}

#[derive(Args)]
struct IpBlocksExport {
    #[arg(short = 'f', long)]
    format: Option<IpBlocksExportFormat>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum IpBlockSeverity {
    #[value(name = "sign_up_requires_approval")]
    SignUpRequiresApproval,
    #[value(name = "sign_up_block")]
    SignUpBlock,
    #[value(name = "no_access")]
    NoAccess,
}

impl From<IpBlockSeverity> for mastodon::models::ip_block::Severity {
    fn from(value: IpBlockSeverity) -> Self {
        match value {
            IpBlockSeverity::SignUpRequiresApproval => Self::SignUpRequiresApproval,
            IpBlockSeverity::SignUpBlock => Self::SignUpBlock,
            IpBlockSeverity::NoAccess => Self::NoAccess,
        }
    }
}

#[derive(Args)]
struct Media {
    #[command(subcommand)]
    command: MediaCommand,
}

#[derive(Subcommand)]
enum MediaCommand {
    #[command(
        about = "Remove remote media files, headers or avatars",
        long_about = "Removes locally cached copies of media attachments (and optionally profile
headers and avatars) from other servers. By default, only media attachments
are removed.
The --days option specifies how old media attachments have to be before
they are removed. In case of avatars and headers, it specifies how old
the last webfinger request and update to the user has to be before they
are pruned. It defaults to 7 days.
If --keep-interacted is specified, any media attached to a status that
was favourited, bookmarked, quoted, replied to, or reblogged by a local
account will be preserved.
If --prune-profiles is specified, only avatars and headers are removed.
If --remove-headers is specified, only headers are removed.
If --include-follows is specified along with --prune-profiles or
--remove-headers, all non-local profiles will be pruned irrespective of
follow status. By default, only accounts that are not followed by or
following anyone locally are pruned."
    )]
    Remove(media::RemoveOptions),
    #[command(
        name = "remove-orphans",
        about = "Scan storage and check for files that do not belong to existing media attachments",
        long_about = "Scans file storage for files that do not belong to existing media attachments. Because this operation
requires iterating over every single file individually, it will be slow.

Please mind that some storage providers charge for the necessary API requests to list objects."
    )]
    RemoveOrphans(media::OrphanOptions),
    #[command(
        about = "Fetch remote media files",
        long_about = "Re-downloads media attachments from other servers. You must specify the
source of media attachments with one of the following options:

Use the --status option to download attachments from a specific status,
using the status local numeric ID.

Use the --account option to download attachments from a specific account,
using username@domain handle of the account.

Use the --domain option to download attachments from a specific domain.

Use the --days option to limit attachments created within days.

By default, attachments that are believed to be already downloaded will
not be re-downloaded. To force re-download of every URL, use --force."
    )]
    Refresh(media::RefreshOptions),
    #[command(about = "Calculate disk space consumed by Mastodon")]
    Usage,
    #[command(about = "Lookup where media is displayed by passing a media URL")]
    Lookup(MediaLookup),
}

#[derive(Args)]
struct MediaLookup {
    url: String,
}

#[derive(Args)]
struct PreviewCards {
    #[command(subcommand)]
    command: PreviewCardsCommand,
}

#[derive(Subcommand)]
enum PreviewCardsCommand {
    #[command(
        about = "Remove preview card media",
        long_about = "Removes local thumbnails for preview cards.\n\nThe --days option sets the age a preview card must be before attached\nmedia will be removed. Preview cards will not be re-fetched unless the\nlink is posted again two weeks after the last usage, so it is not\nrecommended to delete preview card media from within the last 14 days.\n\nWith the --link option, only media from link-type preview cards will be\ndeleted, skipping video and photo cards."
    )]
    Remove(preview_cards::Options),
}

#[derive(Args)]
struct Search {
    #[command(subcommand)]
    command: SearchCommand,
}

#[derive(Args)]
struct Settings {
    #[command(subcommand)]
    command: SettingsCommand,
}

#[derive(Subcommand)]
enum SettingsCommand {
    Registrations(Registrations),
}

#[derive(Args)]
struct Registrations {
    #[command(subcommand)]
    command: RegistrationsCommand,
}

#[derive(Subcommand)]
enum RegistrationsCommand {
    Open,
    Approved(Approved),
    Close,
}

#[derive(Args)]
struct Approved {
    #[arg(long, visible_alias = "require-invite-text", action = ArgAction::SetTrue, conflicts_with = "no_require_reason")]
    require_reason: bool,
    #[arg(long = "no-require-reason", visible_alias = "no-require-invite-text", action = ArgAction::SetTrue)]
    no_require_reason: bool,
}

#[derive(Args)]
struct Upgrade {
    #[command(subcommand)]
    command: UpgradeCommand,
}

#[derive(Subcommand)]
enum UpgradeCommand {
    #[command(
        name = "storage-schema",
        about = "Upgrade storage schema of various file attachments to the latest version",
        long_about = "Iterates over every file attachment of every record and, if its storage schema is outdated, performs the\nnecessary upgrade to the latest one. In practice this means e.g. moving files to different directories.\n\nWill most likely take a long time."
    )]
    StorageSchema(UpgradeStorageSchema),
}

#[derive(Args)]
struct UpgradeStorageSchema {
    #[arg(long)]
    dry_run: bool,
    #[arg(short = 'v', long)]
    verbose: bool,
}

#[derive(Args)]
struct Statuses {
    #[command(subcommand)]
    command: StatusesCommand,
}

#[derive(Subcommand)]
enum StatusesCommand {
    #[command(
        about = "Remove unreferenced statuses",
        long_about = "Remove statuses that are not referenced by local user activity, such as
ones that came from relays, or belonging to users that were once followed
by someone locally but no longer are.

It also removes orphaned records and performs additional cleanup tasks
such as updating statistics and recovering disk space.

This is a computationally heavy procedure that creates extra database
indices before commencing, and removes them afterward."
    )]
    Remove(statuses::Options),
}

#[derive(Subcommand)]
enum SearchCommand {
    Deploy(Deploy),
}

#[derive(Args)]
struct Deploy {
    #[arg(short = 'c', long, default_value_t = 5, allow_hyphen_values = true)]
    concurrency: i64,
    #[arg(short = 'b', long, default_value_t = 100, allow_hyphen_values = true)]
    batch_size: i64,
    #[arg(long, value_delimiter = ',', num_args = 1.., value_parser = parse_index)]
    only: Option<Vec<Index>>,
    #[arg(long, action = ArgAction::SetTrue, conflicts_with = "no_import")]
    import: bool,
    #[arg(long = "no-import", action = ArgAction::SetTrue)]
    no_import: bool,
    #[arg(long, action = ArgAction::SetTrue, conflicts_with = "no_clean")]
    clean: bool,
    #[arg(long = "no-clean", action = ArgAction::SetTrue)]
    no_clean: bool,
    #[arg(long)]
    reset_chewy: bool,
    #[arg(long)]
    only_mapping: bool,
}

fn parse_index(value: &str) -> Result<Index, String> {
    search::index_named(value).ok_or_else(|| format!("invalid index: {value}"))
}

impl From<Deploy> for search::Options {
    fn from(value: Deploy) -> Self {
        Self {
            concurrency: value.concurrency,
            batch_size: value.batch_size,
            only: value.only,
            import: value.import || !value.no_import,
            clean: value.clean || !value.no_clean,
            reset_chewy: value.reset_chewy,
            only_mapping: value.only_mapping,
        }
    }
}

async fn deploy(arguments: Deploy) -> Result<(), Box<dyn std::error::Error>> {
    let options = search::Options::from(arguments);
    search::validate(&options)?;
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let mut database = DbConfig::resolve(env, rails_env, Role::Primary, false);
    database.pool = u32::try_from(options.concurrency.saturating_add(1)).unwrap_or(u32::MAX);
    let pool = database::connect(&database).await?;
    let mut redis = mastodon::config::redis::connect().await?;
    let elasticsearch = Elasticsearch::resolve(env, rails_env);
    let summary = search::deploy(
        &pool,
        &mut redis,
        &elasticsearch,
        &options,
        chrono::Utc::now(),
    )
    .await?;
    if options.only_mapping {
        println!("Updated index mappings");
    } else {
        println!(
            "Indexed {} records, de-indexed {}",
            summary.indexed, summary.deleted
        );
    }
    Ok(())
}

async fn primary_pool(
    env: &mastodon::config::Env,
    rails_env: RailsEnv,
) -> Result<sqlx::PgPool, Box<dyn std::error::Error>> {
    Ok(database::connect(&DbConfig::resolve(env, rails_env, Role::Primary, false)).await?)
}

async fn registrations(command: RegistrationsCommand) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    let mut redis = mastodon::config::redis::connect().await?;
    let runtime_settings =
        mastodon::app::services::activitypub_context::Settings::resolve(env, rails_env);
    let (mode, require_reason) = match command {
        RegistrationsCommand::Open => (settings::RegistrationsMode::Open, None),
        RegistrationsCommand::Approved(arguments) => (
            settings::RegistrationsMode::Approved,
            if arguments.require_reason {
                Some(true)
            } else if arguments.no_require_reason {
                Some(false)
            } else {
                None
            },
        ),
        RegistrationsCommand::Close => (settings::RegistrationsMode::None, None),
    };
    settings::registrations(
        &pool,
        &mut redis,
        &runtime_settings.prefix,
        mode,
        require_reason,
    )
    .await?;
    println!("OK");
    Ok(())
}

async fn canonical_email_blocks(
    command: CanonicalEmailBlocksCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    let (email, outcome) = match command {
        CanonicalEmailBlocksCommand::Find(arguments) => {
            let outcome = canonical_email_blocks::find(&pool, &arguments.email).await?;
            (arguments.email, outcome)
        }
        CanonicalEmailBlocksCommand::Remove(arguments) => {
            let outcome = canonical_email_blocks::remove(&pool, &arguments.email).await?;
            (arguments.email, outcome)
        }
    };
    println!("{}", canonical_email_blocks::message(&email, outcome));
    Ok(())
}

async fn ip_blocks(command: IpBlocksCommand) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    match command {
        IpBlocksCommand::Add(arguments) => {
            let options = ip_blocks::AddOptions {
                severity: arguments.severity.into(),
                comment: arguments.comment,
                duration: arguments.duration,
                force: arguments.force,
            };
            let summary = ip_blocks::add(&pool, &arguments.addresses, &options).await?;
            for message in &summary.messages {
                println!("{message}");
            }
            println!("{}", ip_blocks::add_summary(&summary));
        }
        IpBlocksCommand::Remove(arguments) => {
            let summary = ip_blocks::remove(&pool, &arguments.addresses, arguments.force).await?;
            for message in &summary.messages {
                println!("{message}");
            }
            println!("{}", ip_blocks::remove_summary(&summary));
        }
        IpBlocksCommand::Export(arguments) => {
            let format = match arguments.format.unwrap_or(IpBlocksExportFormat::Plain) {
                IpBlocksExportFormat::Plain => ip_blocks::ExportFormat::Plain,
                IpBlocksExportFormat::Nginx => ip_blocks::ExportFormat::Nginx,
            };
            for line in ip_blocks::export(&pool, format).await? {
                println!("{line}");
            }
        }
    }
    Ok(())
}

async fn email_domain_blocks(
    command: EmailDomainBlocksCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    if matches!(
        &command,
        EmailDomainBlocksCommand::List(arguments)
            if arguments.only_blocked && arguments.only_with_approval
    ) {
        return Err(email_domain_blocks::Error::ConflictingFilters.into());
    }
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    match command {
        EmailDomainBlocksCommand::List(arguments) => {
            let lines = email_domain_blocks::list(
                &pool,
                email_domain_blocks::ListOptions {
                    only_blocked: arguments.only_blocked,
                    only_with_approval: arguments.only_with_approval,
                },
            )
            .await?;
            for line in lines {
                println!("{line}");
            }
        }
        EmailDomainBlocksCommand::Add(arguments) => {
            let summary = email_domain_blocks::add(
                &pool,
                &arguments.domains,
                email_domain_blocks::AddOptions {
                    with_dns_records: arguments.with_dns_records,
                    allow_with_approval: arguments.allow_with_approval,
                },
            )
            .await?;
            for message in &summary.messages {
                println!("{message}");
            }
            println!("{}", email_domain_blocks::add_summary(&summary));
        }
        EmailDomainBlocksCommand::Remove(arguments) => {
            let summary = email_domain_blocks::remove(&pool, &arguments.domains).await?;
            for message in &summary.messages {
                println!("{message}");
            }
            println!("{}", email_domain_blocks::remove_summary(&summary));
        }
    }
    Ok(())
}

async fn domains(command: DomainsCommand) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    match command {
        DomainsCommand::Purge(arguments) => {
            let options = domains::PurgeOptions {
                concurrency: arguments.concurrency,
                verbose: arguments.verbose,
                dry_run: arguments.dry_run,
                limited_federation_mode: arguments.limited_federation_mode,
                by_uri: arguments.by_uri,
                include_subdomains: arguments.include_subdomains,
                purge_domain_blocks: arguments.purge_domain_blocks,
            };
            domains::validate_purge(&options, &arguments.domains)?;
            let pool = primary_pool(env, rails_env).await?;
            if options.dry_run {
                let summary = domains::purge_dry_run(&pool, &options, &arguments.domains).await?;
                print!("{}", domains::purge_output(&summary, &options));
                return Ok(());
            }
            let mut redis = mastodon::config::redis::connect().await?;
            let renderer = mastodon::app::lib::inline_renderer::Renderer::resolve(env, rails_env);
            let backend = mastodon::support::paperclip::storage::Backend::new(
                &mastodon::config::paperclip::resolve_client(env),
            )?;
            let summary = domains::purge(
                &pool,
                &mut redis,
                &renderer,
                &backend,
                &options,
                &arguments.domains,
                chrono::Utc::now(),
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            print!("{}", domains::purge_output(&summary, &options));
        }
        DomainsCommand::Crawl(arguments) => {
            if arguments.concurrency < 1 {
                return Err(domains::Error::InvalidConcurrency.into());
            }
            let pool = primary_pool(env, rails_env).await?;
            let options = domains::CrawlOptions {
                concurrency: arguments.concurrency,
                format: arguments.format,
                exclude_suspended: arguments.exclude_suspended,
            };
            let fetcher = domains::HttpFetcher {
                environment: mastodon::app::lib::request::Environment::resolve(env, rails_env)?,
            };
            let summary = domains::crawl(
                &pool,
                arguments.start,
                &options,
                std::sync::Arc::new(fetcher),
            )
            .await?;
            print!("{}", domains::crawl_output(&summary, options.format));
        }
    }
    Ok(())
}

async fn emoji(command: EmojiCommand) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    let rails_root = mastodon::config::paths::rails_root(env);
    let paperclip =
        mastodon::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy());
    let backend = mastodon::support::paperclip::storage::Backend::new(
        &mastodon::config::paperclip::resolve_client(env),
    )?;
    match command {
        EmojiCommand::Import(arguments) => {
            let mut redis = mastodon::config::redis::connect().await?;
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            let summary = emoji::import(
                &pool,
                &mut redis,
                &arguments.path,
                &emoji::ImportOptions {
                    prefix: arguments.prefix,
                    suffix: arguments.suffix,
                    overwrite: arguments.overwrite,
                    unlisted: arguments.unlisted,
                    category: arguments.category,
                },
                &storage,
            )
            .await?;
            print!("{}", emoji::import_output(&summary));
        }
        EmojiCommand::Export(arguments) => {
            let summary = emoji::export(
                &pool,
                &arguments.path,
                &emoji::ExportOptions {
                    category: arguments.category,
                    overwrite: arguments.overwrite,
                },
                &paperclip,
                &backend,
            )
            .await?;
            print!("{}", emoji::export_output(&summary));
        }
        EmojiCommand::Purge(arguments) => {
            let mut redis = mastodon::config::redis::connect().await?;
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            emoji::purge(
                &pool,
                &mut redis,
                emoji::PurgeOptions {
                    remote_only: arguments.remote_only,
                    suspended_only: arguments.suspended_only,
                },
                &storage,
            )
            .await?;
            println!("OK");
        }
    }
    Ok(())
}

fn prompt(message: &str) -> Result<String, std::io::Error> {
    use std::io::Write;

    print!("{message} ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim_end_matches(['\r', '\n']).to_owned())
}

async fn self_destruct() -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let hosts = mastodon::config::Hosts::resolve(env, rails_env);
    let domain =
        mastodon::config::env::presence(env, "LOCAL_DOMAIN").unwrap_or(&hosts.local_domain);
    if is_blank(domain) {
        return Err(federation::Error::MissingLocalDomain.into());
    }
    let secret = mastodon::config::env::presence(env, "SECRET_KEY_BASE")
        .ok_or(federation::Error::MissingSecretKeyBase)?;
    if federation::enabled(
        mastodon::config::env::get(env, "SELF_DESTRUCT"),
        domain,
        secret,
    )? {
        let pool = primary_pool(env, rails_env).await?;
        let mut redis = mastodon::config::redis::connect().await?;
        print!(
            "{}",
            federation::status_output(federation::status(&pool, &mut redis).await?)
        );
        return Ok(());
    }
    if prompt("Type in the domain of the server to confirm:")? != domain {
        return Err(federation::Error::DomainMismatch.into());
    }
    print!("{}", federation::WARNING);
    let answer = prompt("Are you sure you want to proceed? [y/N]")?;
    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Err(federation::Error::Cancelled.into());
    }
    print!(
        "{}",
        federation::instructions(&federation::self_destruct_value(domain, secret))
    );
    Ok(())
}

async fn upgrade(command: UpgradeCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        UpgradeCommand::StorageSchema(arguments) => {
            let env = mastodon::config::env::process();
            let rails_env = RailsEnv::from_env(env);
            let pool = primary_pool(env, rails_env).await?;
            let rails_root = mastodon::config::paths::rails_root(env);
            let paperclip =
                mastodon::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy());
            let backend = mastodon::support::paperclip::storage::Backend::new(
                &mastodon::config::paperclip::resolve_client(env),
            )?;
            let options = upgrade::Options {
                dry_run: arguments.dry_run,
                verbose: arguments.verbose,
            };
            let summary = upgrade::storage_schema(&pool, &paperclip, &backend, &options).await?;
            for message in &summary.messages {
                println!("{message}");
            }
            println!("{}", upgrade::message(&summary, options.dry_run));
        }
    }
    Ok(())
}

async fn statuses(command: StatusesCommand) -> Result<(), Box<dyn std::error::Error>> {
    let StatusesCommand::Remove(options) = command;
    statuses::validate(&options)?;
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    let mut redis = mastodon::config::redis::connect().await?;
    let rails_root = mastodon::config::paths::rails_root(env);
    let paperclip =
        mastodon::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy());
    let backend = mastodon::support::paperclip::storage::Backend::new(
        &mastodon::config::paperclip::resolve_client(env),
    )?;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip,
        store: &backend,
    };
    let summary = statuses::remove(
        &pool,
        &mut redis,
        &storage,
        mastodon::config::cache_buster::CacheBusterConfig::from_env(env).enabled,
        &options,
        chrono::Utc::now(),
    )
    .await?;
    for message in summary.messages {
        println!("{message}");
    }
    Ok(())
}

async fn feeds(command: FeedsCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        FeedsCommand::Build(arguments) => {
            let options = feeds::BuildOptions {
                all: arguments.all,
                concurrency: arguments.concurrency,
                verbose: arguments.verbose,
                dry_run: arguments.dry_run,
                skip_filled_timelines: arguments.skip_filled_timelines,
            };
            if (options.all || arguments.username.is_none()) && options.concurrency < 1 {
                return Err(feeds::Error::InvalidConcurrency.into());
            }
            let env = mastodon::config::env::process();
            let rails_env = RailsEnv::from_env(env);
            let mut database = DbConfig::resolve(env, rails_env, Role::Primary, false);
            database.pool =
                u32::try_from(options.concurrency.saturating_add(1)).unwrap_or(u32::MAX);
            let pool = database::connect(&database).await?;
            let mut redis = if options.dry_run {
                None
            } else {
                Some(mastodon::config::redis::connect().await?)
            };
            let outcome = feeds::build(
                &pool,
                redis.as_mut(),
                arguments.username.as_deref(),
                &options,
                chrono::Utc::now(),
            )
            .await?;
            println!("{}", feeds::build_message(&outcome, options.dry_run));
        }
        FeedsCommand::Clear => {
            let mut redis = mastodon::config::redis::connect().await?;
            feeds::clear(&mut redis).await?;
            println!("OK");
        }
        FeedsCommand::Vacuum => {
            println!("{}", feeds::VACUUM_HOME_MESSAGE);
            let env = mastodon::config::env::process();
            let rails_env = RailsEnv::from_env(env);
            let database = DbConfig::resolve(env, rails_env, Role::Replica, false);
            let pool = database::connect(&database).await?;
            let mut redis = mastodon::config::redis::connect().await?;
            let now = chrono::Utc::now();
            feeds::vacuum_home(&pool, &mut redis, now).await?;
            println!("{}", feeds::VACUUM_LIST_MESSAGE);
            feeds::vacuum_lists(&pool, &mut redis, now).await?;
        }
    }
    Ok(())
}

async fn preview_cards(options: preview_cards::Options) -> Result<(), Box<dyn std::error::Error>> {
    preview_cards::validate(&options)?;
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let mut database = DbConfig::resolve(env, rails_env, Role::Primary, false);
    database.pool = u32::try_from(options.concurrency.saturating_add(1)).unwrap_or(u32::MAX);
    let pool = database::connect(&database).await?;
    let rails_root = mastodon::config::paths::rails_root(env);
    let paperclip =
        mastodon::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy());
    let backend = mastodon::support::paperclip::storage::Backend::new(
        &mastodon::config::paperclip::resolve_client(env),
    )?;
    let summary =
        preview_cards::remove(&pool, &paperclip, &backend, &options, chrono::Utc::now()).await?;
    println!("{}", preview_cards::message(&summary, &options));
    Ok(())
}

async fn media(command: MediaCommand) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    let rails_root = mastodon::config::paths::rails_root(env);
    let paperclip =
        mastodon::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy());
    match command {
        MediaCommand::Remove(options) => {
            media::validate_remove(&options)?;
            let backend = if options.dry_run {
                mastodon::support::paperclip::storage::Backend::Filesystem
            } else {
                mastodon::support::paperclip::storage::Backend::new(
                    &mastodon::config::paperclip::resolve_client(env),
                )?
            };
            let redis = if options.dry_run {
                None
            } else {
                Some(mastodon::config::redis::connect().await?)
            };
            let summary = media::remove(
                &pool,
                &paperclip,
                &backend,
                redis.as_ref(),
                &options,
                chrono::Utc::now(),
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            print!("{}", media::remove_output(&summary, options.dry_run));
        }
        MediaCommand::RemoveOrphans(options) => {
            let backend = mastodon::support::paperclip::storage::Backend::new(
                &mastodon::config::paperclip::resolve_client(env),
            )?;
            let summary = media::remove_orphans(&pool, &paperclip, &backend, &options).await?;
            for message in &summary.messages {
                println!("{message}");
            }
            print!("{}", media::orphan_output(&summary, options.dry_run));
        }
        MediaCommand::Refresh(options) => {
            let backend = if options.dry_run {
                mastodon::support::paperclip::storage::Backend::Filesystem
            } else {
                mastodon::support::paperclip::storage::Backend::new(
                    &mastodon::config::paperclip::resolve_client(env),
                )?
            };
            let redis = if options.dry_run {
                None
            } else {
                Some(mastodon::config::redis::connect().await?)
            };
            let summary = media::refresh(
                &pool,
                &paperclip,
                &backend,
                redis.as_ref(),
                &media::Downloader {
                    environment: &mastodon::app::lib::request::Environment::resolve(
                        env, rails_env,
                    )?,
                    binaries: &mastodon::models::media_attachment::Binaries::resolve(env),
                },
                &options,
                chrono::Utc::now(),
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            print!("{}", media::refresh_output(&summary, options.dry_run));
        }
        MediaCommand::Usage => print!("{}", media::usage_output(&media::usage(&pool).await?)),
        MediaCommand::Lookup(arguments) => {
            let renderer = mastodon::app::lib::inline_renderer::Renderer::resolve(env, rails_env);
            println!("{}", media::lookup(&pool, &renderer, &arguments.url).await?);
        }
    }
    Ok(())
}

async fn accounts(command: AccountsCommand) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let pool = primary_pool(env, rails_env).await?;
    let mut redis = mastodon::config::redis::connect().await?;
    let environment = mastodon::app::lib::request::Environment::resolve(env, rails_env)?;
    let runtime =
        mastodon::app::services::activitypub_context::Runtime::resolve(env, rails_env, environment);
    let rails_root = mastodon::config::paths::rails_root(env);
    let paperclip =
        mastodon::config::paperclip::resolve(env, rails_env, &rails_root.to_string_lossy());
    let now = chrono::Utc::now();
    match command {
        AccountsCommand::Rotate(arguments) => {
            let count = accounts::rotate(
                &pool,
                &mut redis,
                &runtime.renderer.ctx,
                arguments.username.as_deref(),
                arguments.all,
            )
            .await?;
            print!("{}", accounts::rotate_output(arguments.all, count));
        }
        AccountsCommand::Create(arguments) => {
            let backend = if arguments.force {
                runtime.storage_backend()?
            } else {
                mastodon::support::paperclip::storage::Backend::Filesystem
            };
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            let registrations_mode = runtime
                .settings
                .read_string(&pool, &mut redis, "registrations_mode")
                .await?;
            let email_allowlist =
                mastodon::config::env::get(env, "EMAIL_DOMAIN_ALLOWLIST").unwrap_or_default();
            let email_denylist =
                mastodon::config::env::get(env, "EMAIL_DOMAIN_DENYLIST").unwrap_or_default();
            let postpone_confirmation_emails = runtime
                .settings
                .read_bool(&pool, &mut redis, "postpone_confirmation_emails")
                .await?;
            let mut context = mastodon::app::services::delete_account_service::Context {
                pool: &pool,
                redis: &mut redis,
                ap_ctx: &runtime.renderer.ctx,
                now,
            };
            let outcome = accounts::create(
                &mut context,
                &storage,
                &arguments.username,
                &accounts::CreateOptions {
                    email: arguments.email,
                    confirmed: arguments.confirmed,
                    role: arguments.role,
                    reattach: arguments.reattach,
                    force: arguments.force,
                    approve: arguments.approve,
                },
                &mastodon::models::user::SignUpContext {
                    registrations_mode: &registrations_mode,
                    require_invite_text: false,
                    email_allowlist,
                    email_denylist,
                    min_age: None,
                    postpone_confirmation_emails,
                    rails_env,
                    pepper: None,
                },
                now,
            )
            .await?;
            print!("{}", accounts::create_output(&outcome));
        }
        AccountsCommand::Modify(arguments) => {
            let registrations_mode = runtime
                .settings
                .read_string(&pool, &mut redis, "registrations_mode")
                .await?;
            let password = accounts::modify(
                &pool,
                &mut redis,
                &arguments.username,
                &accounts::ModifyOptions {
                    role: arguments.role,
                    remove_role: arguments.remove_role,
                    email: arguments.email,
                    confirm: arguments.confirm,
                    enable: arguments.enable,
                    disable: arguments.disable,
                    disable_2fa: arguments.disable_2fa,
                    disable_sign_in_token: arguments.disable_sign_in_token,
                    approve: arguments.approve,
                    reset_password: arguments.reset_password,
                },
                &registrations_mode,
                rails_env,
                now,
            )
            .await?;
            print!("{}", accounts::modify_output(password.as_deref()));
        }
        AccountsCommand::Delete(arguments) => {
            let backend = if arguments.dry_run {
                mastodon::support::paperclip::storage::Backend::Filesystem
            } else {
                runtime.storage_backend()?
            };
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            let mut context = mastodon::app::services::delete_account_service::Context {
                pool: &pool,
                redis: &mut redis,
                ap_ctx: &runtime.renderer.ctx,
                now,
            };
            let summary = accounts::delete(
                &mut context,
                &storage,
                arguments.username.as_deref(),
                arguments.email.as_deref(),
                arguments.dry_run,
            )
            .await?;
            print!("{}", accounts::delete_output(summary));
        }
        AccountsCommand::Merge(arguments) => {
            let backend = runtime.storage_backend()?;
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            accounts::merge(
                &pool,
                &mut redis,
                &storage,
                &runtime.renderer.ctx,
                &arguments.from,
                &arguments.to,
                arguments.force,
            )
            .await?;
            println!("OK");
        }
        AccountsCommand::Backup(arguments) => {
            accounts::backup(&pool, &mut redis, &arguments.username).await?;
            println!("OK");
        }
        AccountsCommand::Cull(arguments) => {
            let backend = if arguments.dry_run {
                mastodon::support::paperclip::storage::Backend::Filesystem
            } else {
                runtime.storage_backend()?
            };
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            let mut context = mastodon::app::services::delete_account_service::Context {
                pool: &pool,
                redis: &mut redis,
                ap_ctx: &runtime.renderer.ctx,
                now,
            };
            let summary = accounts::cull(
                &mut context,
                &storage,
                std::sync::Arc::new(accounts::HttpCullFetcher::new(
                    runtime.environment.clone(),
                    now,
                )),
                &arguments.domains,
                arguments.concurrency,
                arguments.dry_run,
                now,
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            print!("{}", accounts::cull_output(&summary, arguments.dry_run));
        }
        AccountsCommand::Refresh(arguments) => {
            let backend = if arguments.dry_run {
                mastodon::support::paperclip::storage::Backend::Filesystem
            } else {
                runtime.storage_backend()?
            };
            let summary = accounts::refresh(
                &pool,
                &redis,
                &paperclip,
                &backend,
                &runtime.environment,
                &accounts::RefreshOptions {
                    usernames: &arguments.usernames,
                    all: arguments.all,
                    domain: arguments.domain.as_deref(),
                    concurrency: arguments.concurrency,
                    dry_run: arguments.dry_run,
                },
                now,
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            if arguments.verbose {
                for id in &summary.processed_ids {
                    println!("Processing {id}");
                }
            }
            print!("{}", accounts::refresh_output(&summary, arguments.dry_run));
        }
        AccountsCommand::Follow(arguments) => {
            let summary = accounts::follow(
                &pool,
                &redis,
                &runtime.config,
                &runtime.renderer,
                &arguments.username,
                arguments.concurrency,
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            if arguments.verbose {
                for id in &summary.processed_ids {
                    println!("Processing {id}");
                }
            }
            print!("{}", accounts::follow_output(&summary));
        }
        AccountsCommand::Unfollow(arguments) => {
            let summary = accounts::unfollow(
                &pool,
                &redis,
                &runtime.renderer,
                &arguments.username,
                arguments.concurrency,
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            if arguments.verbose {
                for id in &summary.processed_ids {
                    println!("Processing {id}");
                }
            }
            print!("{}", accounts::unfollow_output(&summary));
        }
        AccountsCommand::ResetRelationships(arguments) => {
            let summary = accounts::reset_relationships(
                &pool,
                &mut redis,
                &runtime.renderer,
                &arguments.username,
                arguments.follows,
                arguments.followers,
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            print!("{}", accounts::reset_relationships_output(&summary));
        }
        AccountsCommand::Approve(arguments) => {
            if accounts::approve(
                &pool,
                &mut redis,
                arguments.username.as_deref(),
                arguments.all,
                arguments.number,
                now,
            )
            .await?
            {
                println!("OK");
            }
        }
        AccountsCommand::Prune(arguments) => {
            let backend = if arguments.dry_run {
                mastodon::support::paperclip::storage::Backend::Filesystem
            } else {
                runtime.storage_backend()?
            };
            let summary = accounts::prune(
                &pool,
                &redis,
                &paperclip,
                &backend,
                &runtime.renderer.ctx,
                arguments.concurrency,
                arguments.dry_run,
            )
            .await?;
            for (id, error) in &summary.errors {
                eprintln!("Error processing {id}: {error}");
            }
            print!("{}", accounts::prune_output(&summary, arguments.dry_run));
        }
        AccountsCommand::Migrate(arguments) => {
            let date = mastodon::app::services::activitypub_context::http_date(now);
            let loader = runtime.loader(&date);
            let mut context = runtime.context(&pool, &mut redis, &loader, &date, now);
            let backend = runtime.storage_backend()?;
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            let (source, target) = accounts::migrate(
                &mut context,
                &storage,
                &arguments.username,
                arguments.replay,
                arguments.target.as_deref(),
                arguments.force,
                now,
            )
            .await?;
            print!("{}", accounts::migrate_output(&source, &target));
        }
    }
    Ok(())
}

fn affirmative(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

async fn maintenance(command: MaintenanceCommand) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        MaintenanceCommand::FixDuplicates => {
            let env = mastodon::config::env::process();
            let rails_env = RailsEnv::from_env(env);
            let pool = primary_pool(env, rails_env).await?;
            let mut redis = mastodon::config::redis::connect().await?;
            let readiness = maintenance::readiness(&pool, &mut redis).await?;
            if readiness.newer_than_supported {
                println!("Your version of the database schema is more recent than this script, this may cause unexpected errors.");
                if !affirmative(&prompt("Continue anyway? (Yes/No)")?) {
                    return Err(maintenance::Error::SchemaTooNew.into());
                }
            }
            println!("This task will take a long time to run and is potentially destructive.");
            println!("Please make sure to stop Mastodon and have a backup.");
            if !affirmative(&prompt("Continue? (Yes/No)")?) {
                return Err(maintenance::Error::Cancelled.into());
            }
            let summary = maintenance::fix_duplicates(&pool, &mut redis, |accounts| {
                println!(
                    "Multiple local accounts were found for username '{}'.",
                    accounts[0].username
                );
                println!("All those accounts are distinct accounts but only the most recently-created one is fully-functional.");
                for (index, account) in accounts.iter().enumerate() {
                    println!(
                        "{index:2}. {}: created at: {}; updated at: {}; last logged in at: {}; statuses: {:5}; last status at: {}",
                        account.username,
                        account.created_at,
                        account.updated_at,
                        account
                            .last_sign_in_at
                            .map(|stamp| stamp.to_string())
                            .unwrap_or_else(|| "N/A".to_owned()),
                        account.statuses_count,
                        account
                            .last_status_at
                            .map(|stamp| stamp.to_string())
                            .unwrap_or_else(|| "N/A".to_owned())
                    );
                }
                println!("Please chose the one to keep unchanged, other ones will be automatically renamed.");
                let answer = prompt("Account to keep unchanged: [0]")?;
                if answer.trim().is_empty() {
                    Ok(0)
                } else {
                    answer
                        .trim()
                        .parse::<usize>()
                        .map_err(|_| maintenance::Error::InvalidSelection)
                }
            })
            .await?;
            print!("{}", maintenance::output(&summary));
        }
    }
    Ok(())
}

async fn cache_clear() -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    if rails_env.is_production() {
        let config =
            mastodon::support::redis_configuration::Config::cache_in(env, rails_env.is_test());
        let mut redis = mastodon::config::redis::connect_with(&config).await?;
        cache::clear(Some(&mut redis)).await?;
    } else {
        cache::clear(None).await?;
    }
    println!("OK");
    Ok(())
}

async fn cache_recount(arguments: CacheRecount) -> Result<(), Box<dyn std::error::Error>> {
    let kind = cache::recount_type(&arguments.kind)?;
    if arguments.concurrency < 1 {
        return Err(cache::Error::InvalidConcurrency.into());
    }
    let env = mastodon::config::env::process();
    let rails_env = RailsEnv::from_env(env);
    let mut database = DbConfig::resolve(env, rails_env, Role::Primary, false);
    database.pool = u32::try_from(arguments.concurrency.saturating_add(1)).unwrap_or(u32::MAX);
    let pool = database::connect(&database).await?;
    let summary = cache::recount(&pool, kind, arguments.concurrency, arguments.verbose).await?;
    println!();
    println!("{}", cache::recount_message(&summary));
    Ok(())
}

async fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    if cli.version {
        println!(
            "{}",
            mastodon::support::version::to_s_from_env(mastodon::config::env::process())
        );
        return Ok(());
    }
    match cli.command {
        Some(Command::Accounts(arguments)) => accounts(arguments.command).await,
        Some(Command::Cache(cache)) => match cache.command {
            CacheCommand::Clear => cache_clear().await,
            CacheCommand::Recount(arguments) => cache_recount(arguments).await,
        },
        Some(Command::CanonicalEmailBlocks(arguments)) => {
            canonical_email_blocks(arguments.command).await
        }
        Some(Command::Domains(arguments)) => domains(arguments.command).await,
        Some(Command::EmailDomainBlocks(arguments)) => email_domain_blocks(arguments.command).await,
        Some(Command::Emoji(arguments)) => emoji(arguments.command).await,
        Some(Command::Feeds(arguments)) => feeds(arguments.command).await,
        Some(Command::IpBlocks(arguments)) => ip_blocks(arguments.command).await,
        Some(Command::Media(arguments)) => media(arguments.command).await,
        Some(Command::Maintenance(arguments)) => maintenance(arguments.command).await,
        Some(Command::PreviewCards(arguments)) => match arguments.command {
            PreviewCardsCommand::Remove(arguments) => preview_cards(arguments).await,
        },
        Some(Command::Search(search)) => match search.command {
            SearchCommand::Deploy(arguments) => deploy(arguments).await,
        },
        Some(Command::Settings(settings)) => match settings.command {
            SettingsCommand::Registrations(registrations_command) => {
                registrations(registrations_command.command).await
            }
        },
        Some(Command::Statuses(arguments)) => statuses(arguments.command).await,
        Some(Command::Upgrade(arguments)) => upgrade(arguments.command).await,
        Some(Command::SelfDestruct) => self_destruct().await,
        None => Ok(()),
    }
}

#[tokio::main]
pub async fn start(args: Vec<std::ffi::OsString>) -> ExitCode {
    let env = mastodon::config::env::process();
    let rails_env = match mastodon::config::env::require_rails_env(env) {
        Ok(rails_env) => rails_env,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let _telemetry = match mastodon::config::logging::init(env, rails_env, "tootctl") {
        Ok(telemetry) => telemetry,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match run(Cli::parse_from(args)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            match error.downcast_ref::<search::Error>() {
                Some(error) => eprintln!("{}", error.user_message()),
                None => eprintln!("{error}"),
            }
            ExitCode::FAILURE
        }
    }
}
