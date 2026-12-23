#!/bin/bash
# Admin commands on A. Runs on the server as root: A_HOST=<host> MAIL=<address template> bash t_cli.sh <run-id>
R=$1; U=cli$R; FAILS=0
M=/root/mctl
addr() { echo "${MAIL/"{}"/$1}"; }
q() { sudo -u postgres psql -d mastodon_production -Atc "$1"; }
ok() { if [ "$1" = 0 ]; then echo "  ok   $2"; else echo "  FAIL $2  -- $3"; FAILS=$((FAILS+1)); fi; }
t() { name=$1; shift; out=$("$@" 2>&1); code=$?; ok $code "$name" "$(echo "$out" | tail -3 | tr '\n' ' ' | cut -c1-300)"; }
has() { echo "$out" | grep -qiE "$1"; ok $? "$2" "$(echo "$out" | tail -3 | tr '\n' ' ' | cut -c1-300)"; }
eq() { [ "$1" = "$2" ]; ok $? "$3" "got '$1' want '$2'"; }

echo "— accounts"
t "create" $M accounts create $U --email "$(addr $U)" --confirmed --role Moderator
has "password" "create prints the password"
eq "$(q "select u.confirmed_at is not null, r.name from users u join accounts a on a.id=u.account_id left join user_roles r on r.id=u.role_id where a.username='$U' and a.domain is null")" "t|Moderator" "created confirmed with role"
t "create duplicate refused" bash -c "! $M accounts create $U --email $(addr x$U)"
t "disable" $M accounts modify $U --disable
eq "$(q "select disabled from users u join accounts a on a.id=u.account_id where a.username='$U'")" "t" "disabled in DB"
t "enable" $M accounts modify $U --enable
t "reset password" $M accounts modify $U --reset-password
has "password" "new password printed"
t "remove role" $M accounts modify $U --remove-role
eq "$(q "select coalesce(u.role_id::text,'none') from users u join accounts a on a.id=u.account_id where a.username='$U'")" "none" "role removed"
t "change email" $M accounts modify $U --email "$(addr ${U}b)" --confirm
eq "$(q "select email from users u join accounts a on a.id=u.account_id where a.username='$U'")" "$(addr ${U}b)" "email changed"
KEYQ="select string_agg(md5(k.public_key), ',') from keypairs k join accounts a on a.id=k.account_id where a.username='$U' and a.domain is null"
KEY1=$(q "$KEYQ")
t "rotate keys" $M accounts rotate $U
KEY2=$(q "$KEYQ")
[ -n "$KEY2" ] && [ "$KEY1" != "$KEY2" ]; ok $? "keys rotated" "$KEY1 -> $KEY2"
eq "$(q "select public_key from accounts where username='$U' and domain is null")" "" "public_key column emptied, as upstream"
t "backup" $M accounts backup $U
sleep 20
eq "$(q "select count(*)>0 from backups b join users u on u.id=b.user_id join accounts a on a.id=u.account_id where a.username='$U' and b.processed")" "t" "backup processed"
LOCAL=$(q "select count(*) from accounts a join users u on u.account_id=a.id where a.domain is null and a.username<>'$U' and a.suspended_at is null and u.approved and u.confirmed_at is not null and not u.disabled and a.moved_to_account_id is null")
t "follow" $M accounts follow $U
sleep 5
F=$(q "select count(*) from follows f join accounts a on a.id=f.target_account_id where a.username='$U' and a.domain is null")
[ "$F" -ge 1 ]; ok $? "all local accounts follow ($F of $LOCAL)"
t "unfollow" $M accounts unfollow $U
sleep 5
eq "$(q "select count(*) from follows f join accounts a on a.id=f.target_account_id where a.username='$U' and a.domain is null")" "0" "unfollowed"
t "cull dry run" $M accounts cull --dry-run
t "prune dry run" $M accounts prune --dry-run
t "refresh dry run" $M accounts refresh --all --dry-run
t "approve all pending" $M accounts approve --all
t "delete dry run" $M accounts delete $U --dry-run
eq "$(q "select count(*) from accounts where username='$U' and domain is null and suspended_at is null")" "1" "dry run kept the account"
t "delete" $M accounts delete $U
sleep 10
eq "$(q "select count(*) from users u join accounts a on a.id=u.account_id where a.username='$U'")" "0" "user deleted"

echo "— blocks"
t "email domain block add" $M email_domain_blocks add spam-$R.example
eq "$(q "select count(*) from email_domain_blocks where domain='spam-$R.example'")" "1" "email domain block stored"
t "email domain block list" $M email_domain_blocks list
has "spam-$R.example" "listed"
t "email domain block remove" $M email_domain_blocks remove spam-$R.example
eq "$(q "select count(*) from email_domain_blocks where domain='spam-$R.example'")" "0" "removed"
t "ip block add" $M ip_blocks add 198.51.100.0/24 --severity no_access --comment $R
t "ip block export" $M ip_blocks export --format nginx
has "198.51.100.0/24" "exported as nginx deny"
t "ip block remove" $M ip_blocks remove 198.51.100.0/24
eq "$(q "select count(*) from ip_blocks where ip='198.51.100.0/24'")" "0" "ip block removed"
t "canonical email find" $M canonical_email_blocks find nobody$R@gmail.com
t "domains purge (unknown domain)" $M domains purge nothing-$R.example --dry-run

echo "— emoji"
D=$(mktemp -d); chmod 777 $D
vips black $D/a.png 32 32 && vips black $D/b.png 32 32 && tar -C $D -czf $D/pack.tar.gz a.png b.png
t "emoji import" $M emoji import $D/pack.tar.gz --prefix c$R --category cli$R
eq "$(q "select count(*) from custom_emojis where shortcode in ('c${R}a','c${R}b') and domain is null")" "2" "two emoji imported"
mkdir -m 777 $D/out
t "emoji export" $M emoji export $D/out --category cli$R
[ -f $D/out/export.tar.gz ] && [ "$(tar -tzf $D/out/export.tar.gz | wc -l)" -ge 2 ]; ok $? "export archive has both" "$(ls -la $D/out 2>&1)"
t "emoji purge remote only" $M emoji purge --remote-only
eq "$(q "select count(*) from custom_emojis where shortcode in ('c${R}a','c${R}b')")" "2" "local emoji kept by remote-only purge"
q "delete from custom_emojis where shortcode in ('c${R}a','c${R}b')" >/dev/null

echo "— feeds, cache, media, statuses"
t "feeds build admin" $M feeds build admin
t "feeds build all" $M feeds build --all
t "cache clear" $M cache clear
t "cache recount accounts" $M cache recount accounts
t "cache recount statuses" $M cache recount statuses
t "media usage" $M media usage
has "attachments" "usage lists attachments"
URL=$(q "select 'https://$A_HOST/system/' || case when remote_url = '' then '' else 'cache/' end || 'media_attachments/files/' || lpad(id::text,18,'0') from media_attachments where status_id is not null and file_file_name is not null order by remote_url = '' desc, id desc limit 1" | sed -E 's#files/(...)(...)(...)(...)(...)(...)#files/\1/\2/\3/\4/\5/\6/original/x.jpg#')
t "media lookup" $M media lookup "$URL"
has "/@.+/[0-9]+" "lookup prints the status URL"
t "media remove dry run" $M media remove --days 1 --dry-run
t "media remove-orphans dry run" $M media remove-orphans --dry-run
t "preview cards remove dry run" $M preview_cards remove --days 1 --dry-run
t "statuses remove (nothing that old)" $M statuses remove --days 3650
t "upgrade storage-schema dry run" $M upgrade storage-schema --dry-run

echo "— settings and misc"
MODE=$(q "select value from settings where var='registrations_mode'")
t "registrations open" $M settings registrations open
eq "$(q "select value from settings where var='registrations_mode'")" "--- open" "mode open"
t "registrations close" $M settings registrations close
eq "$(q "select value from settings where var='registrations_mode'")" "--- none" "mode none"
t "registrations approved" $M settings registrations approved
eq "$(q "select value from settings where var='registrations_mode'")" "--- approved" "mode approved"
case "$MODE" in *open) $M settings registrations open;; *none) $M settings registrations close;; esac >/dev/null
t "migrate (nothing pending)" $M migrate
t "vapid key" $M webpush-generate-vapid-key
has "VAPID_PRIVATE_KEY=.+" "vapid keys printed"
t "encryption secrets" $M db-encryption-init
t "unique job locks cleared" $M sidekiq-unique-jobs-delete-all-locks
out=$($M search deploy 2>&1); code=$?
[ $code != 0 ]; ok $? "search deploy fails without Elasticsearch, as upstream" "$code $(echo "$out" | tail -2)"
rm -rf $D
echo; echo "$FAILS failed"
[ "$FAILS" = 0 ]
