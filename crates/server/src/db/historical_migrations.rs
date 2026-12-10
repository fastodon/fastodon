use openssl::{
    hash::MessageDigest,
    symm::{Cipher, Crypter, Mode},
};
use redis::AsyncCommands;
use sqlx::{Connection, PgConnection};

pub struct Migration {
    pub version: i64,
    pub sql: &'static str,
}

pub static MIGRATIONS: [Migration; 553] = [
    Migration {
        version: 20160220174730,
        sql: "CREATE TABLE \"accounts\" (\"id\" serial NOT NULL PRIMARY KEY, \"username\" character varying DEFAULT '' NOT NULL, \"domain\" character varying, \"verify_token\" character varying DEFAULT '' NOT NULL, \"secret\" character varying DEFAULT '' NOT NULL, \"private_key\" text, \"public_key\" text DEFAULT '' NOT NULL, \"remote_url\" character varying DEFAULT '' NOT NULL, \"salmon_url\" character varying DEFAULT '' NOT NULL, \"hub_url\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_accounts_on_username_and_domain\" ON \"accounts\" (\"username\", \"domain\")",
    },
    Migration {
        version: 20160220211917,
        sql: "CREATE TABLE \"statuses\" (\"id\" serial NOT NULL PRIMARY KEY, \"uri\" character varying DEFAULT '' NOT NULL, \"account_id\" integer NOT NULL, \"text\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_statuses_on_uri\" ON \"statuses\" (\"uri\")",
    },
    Migration {
        version: 20160221003140,
        sql: "CREATE TABLE \"users\" (\"id\" serial NOT NULL PRIMARY KEY, \"email\" character varying DEFAULT '' NOT NULL, \"account_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_users_on_email\" ON \"users\" (\"email\")",
    },
    Migration {
        version: 20160221003621,
        sql: "CREATE TABLE \"follows\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"target_account_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_follows_on_account_id_and_target_account_id\" ON \"follows\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20160222122600,
        sql: "CREATE TABLE \"stream_entries\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer, \"activity_id\" integer, \"activity_type\" character varying, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20160222143943,
        sql: "ALTER TABLE \"accounts\" ADD \"note\" text DEFAULT '' NOT NULL, ADD \"display_name\" character varying DEFAULT '' NOT NULL, ADD \"uri\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20160223162837,
        sql: "ALTER TABLE \"statuses\" ADD \"in_reply_to_id\" integer, ADD \"reblog_of_id\" integer",
    },
    Migration {
        version: 20160223164502,
        sql: "ALTER TABLE \"statuses\" ALTER COLUMN \"uri\" TYPE character varying; ALTER TABLE \"statuses\" ALTER COLUMN \"uri\" DROP DEFAULT; ALTER TABLE \"statuses\" ALTER COLUMN \"uri\" DROP NOT NULL",
    },
    Migration {
        version: 20160223165723,
        sql: "ALTER TABLE \"statuses\" ADD \"url\" character varying DEFAULT NULL",
    },
    Migration {
        version: 20160223165855,
        sql: "ALTER TABLE \"accounts\" ADD \"url\" character varying DEFAULT NULL",
    },
    Migration {
        version: 20160223171800,
        sql: "CREATE TABLE \"favourites\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"status_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_favourites_on_account_id_and_status_id\" ON \"favourites\" (\"account_id\", \"status_id\")",
    },
    Migration {
        version: 20160224223247,
        sql: "CREATE TABLE \"mentions\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer, \"status_id\" integer, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_mentions_on_account_id_and_status_id\" ON \"mentions\" (\"account_id\", \"status_id\")",
    },
    Migration {
        version: 20160227230233,
        sql: "ALTER TABLE \"accounts\" ADD \"avatar_file_name\" character varying; ALTER TABLE \"accounts\" ADD \"avatar_content_type\" character varying; ALTER TABLE \"accounts\" ADD \"avatar_file_size\" integer; ALTER TABLE \"accounts\" ADD \"avatar_updated_at\" timestamp",
    },
    Migration {
        version: 20160305115639,
        sql: "ALTER TABLE \"users\" ADD \"encrypted_password\" character varying DEFAULT '' NOT NULL, ADD \"reset_password_token\" character varying, ADD \"reset_password_sent_at\" timestamp, ADD \"remember_created_at\" timestamp, ADD \"sign_in_count\" integer DEFAULT 0 NOT NULL, ADD \"current_sign_in_at\" timestamp, ADD \"last_sign_in_at\" timestamp, ADD \"current_sign_in_ip\" inet, ADD \"last_sign_in_ip\" inet; CREATE UNIQUE INDEX \"index_users_on_reset_password_token\" ON \"users\" (\"reset_password_token\")",
    },
    Migration {
        version: 20160306172223,
        sql: "CREATE TABLE \"oauth_applications\" (\"id\" serial NOT NULL PRIMARY KEY, \"name\" character varying NOT NULL, \"uid\" character varying NOT NULL, \"secret\" character varying NOT NULL, \"redirect_uri\" text NOT NULL, \"scopes\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp, \"updated_at\" timestamp); CREATE UNIQUE INDEX \"index_oauth_applications_on_uid\" ON \"oauth_applications\" (\"uid\"); CREATE TABLE \"oauth_access_grants\" (\"id\" serial NOT NULL PRIMARY KEY, \"resource_owner_id\" integer NOT NULL, \"application_id\" integer NOT NULL, \"token\" character varying NOT NULL, \"expires_in\" integer NOT NULL, \"redirect_uri\" text NOT NULL, \"created_at\" timestamp NOT NULL, \"revoked_at\" timestamp, \"scopes\" character varying); CREATE UNIQUE INDEX \"index_oauth_access_grants_on_token\" ON \"oauth_access_grants\" (\"token\"); CREATE TABLE \"oauth_access_tokens\" (\"id\" serial NOT NULL PRIMARY KEY, \"resource_owner_id\" integer, \"application_id\" integer, \"token\" character varying NOT NULL, \"refresh_token\" character varying, \"expires_in\" integer, \"revoked_at\" timestamp, \"created_at\" timestamp NOT NULL, \"scopes\" character varying); CREATE UNIQUE INDEX \"index_oauth_access_tokens_on_token\" ON \"oauth_access_tokens\" (\"token\"); CREATE INDEX \"index_oauth_access_tokens_on_resource_owner_id\" ON \"oauth_access_tokens\" (\"resource_owner_id\"); CREATE UNIQUE INDEX \"index_oauth_access_tokens_on_refresh_token\" ON \"oauth_access_tokens\" (\"refresh_token\")",
    },
    Migration {
        version: 20160312193225,
        sql: "ALTER TABLE \"accounts\" ADD \"header_file_name\" character varying; ALTER TABLE \"accounts\" ADD \"header_content_type\" character varying; ALTER TABLE \"accounts\" ADD \"header_file_size\" integer; ALTER TABLE \"accounts\" ADD \"header_updated_at\" timestamp",
    },
    Migration {
        version: 20160314164231,
        sql: "ALTER TABLE \"oauth_applications\" ADD \"owner_id\" integer, ADD \"owner_type\" character varying; CREATE INDEX \"index_oauth_applications_on_owner_id_and_owner_type\" ON \"oauth_applications\" (\"owner_id\", \"owner_type\")",
    },
    Migration {
        version: 20160316103650,
        sql: "CREATE INDEX \"index_users_on_account_id\" ON \"users\" (\"account_id\"); CREATE INDEX \"index_statuses_on_account_id\" ON \"statuses\" (\"account_id\"); CREATE INDEX \"index_statuses_on_in_reply_to_id\" ON \"statuses\" (\"in_reply_to_id\"); CREATE INDEX \"index_statuses_on_reblog_of_id\" ON \"statuses\" (\"reblog_of_id\"); CREATE INDEX \"index_stream_entries_on_account_id\" ON \"stream_entries\" (\"account_id\"); CREATE INDEX \"index_stream_entries_on_activity_id_and_activity_type\" ON \"stream_entries\" (\"activity_id\", \"activity_type\")",
    },
    Migration {
        version: 20160322193748,
        sql: "ALTER TABLE \"accounts\" ADD \"avatar_remote_url\" character varying DEFAULT NULL",
    },
    Migration {
        version: 20160325130944,
        sql: "ALTER TABLE \"users\" ADD \"admin\" boolean DEFAULT FALSE",
    },
    Migration {
        version: 20160826155805,
        sql: "ALTER TABLE \"oauth_applications\" ADD \"superapp\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20160905150353,
        sql: "CREATE TABLE \"media_attachments\" (\"id\" serial NOT NULL PRIMARY KEY, \"status_id\" integer DEFAULT NULL, \"file_file_name\" character varying, \"file_content_type\" character varying, \"file_file_size\" integer, \"file_updated_at\" timestamp, \"remote_url\" character varying DEFAULT '' NOT NULL, \"account_id\" integer, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_media_attachments_on_status_id\" ON \"media_attachments\" (\"status_id\")",
    },
    Migration {
        version: 20160919221059,
        sql: "ALTER TABLE \"accounts\" ADD \"subscription_expires_at\" timestamp DEFAULT NULL",
    },
    Migration {
        version: 20160920003904,
        sql: "ALTER TABLE \"accounts\" DROP COLUMN \"verify_token\"",
    },
    Migration {
        version: 20160926213048,
        sql: "DROP INDEX  \"index_oauth_applications_on_owner_id_and_owner_type\"; ALTER TABLE \"oauth_applications\" DROP COLUMN \"owner_id\", DROP COLUMN \"owner_type\"",
    },
    Migration {
        version: 20161003142332,
        sql: "ALTER TABLE \"users\" ADD \"confirmation_token\" character varying, ADD \"confirmed_at\" timestamp, ADD \"confirmation_sent_at\" timestamp, ADD \"unconfirmed_email\" character varying; CREATE UNIQUE INDEX \"index_users_on_confirmation_token\" ON \"users\" (\"confirmation_token\")",
    },
    Migration {
        version: 20161003145426,
        sql: "CREATE TABLE \"blocks\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"target_account_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_blocks_on_account_id_and_target_account_id\" ON \"blocks\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20161006213403,
        sql: "CREATE TABLE \"settings\" (\"id\" serial NOT NULL PRIMARY KEY, \"var\" character varying NOT NULL, \"value\" text, \"target_type\" character varying NOT NULL, \"target_id\" integer NOT NULL, \"created_at\" timestamp, \"updated_at\" timestamp); CREATE INDEX \"index_settings_on_target_type_and_target_id\" ON \"settings\" (\"target_type\", \"target_id\"); CREATE UNIQUE INDEX \"index_settings_on_target_type_and_target_id_and_var\" ON \"settings\" (\"target_type\", \"target_id\", \"var\")",
    },
    Migration {
        version: 20161009120834,
        sql: "CREATE TABLE \"domain_blocks\" (\"id\" serial NOT NULL PRIMARY KEY, \"domain\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_domain_blocks_on_domain\" ON \"domain_blocks\" (\"domain\")",
    },
    Migration {
        version: 20161027172456,
        sql: "ALTER TABLE \"accounts\" ADD \"silenced\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20161104173623,
        sql: "CREATE TABLE \"tags\" (\"id\" serial NOT NULL PRIMARY KEY, \"name\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_tags_on_name\" ON \"tags\" (\"name\")",
    },
    Migration {
        version: 20161105130633,
        sql: "CREATE TABLE \"statuses_tags\" (\"status_id\" integer NOT NULL, \"tag_id\" integer NOT NULL); CREATE INDEX \"index_statuses_tags_on_tag_id\" ON \"statuses_tags\" (\"tag_id\"); CREATE UNIQUE INDEX \"index_statuses_tags_on_tag_id_and_status_id\" ON \"statuses_tags\" (\"tag_id\", \"status_id\")",
    },
    Migration {
        version: 20161116162355,
        sql: "ALTER TABLE \"users\" ADD \"locale\" character varying",
    },
    Migration {
        version: 20161119211120,
        sql: "CREATE TABLE \"notifications\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer, \"activity_id\" integer, \"activity_type\" character varying, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_notifications_on_account_id\" ON \"notifications\" (\"account_id\"); CREATE UNIQUE INDEX \"account_activity\" ON \"notifications\" (\"account_id\", \"activity_id\", \"activity_type\")",
    },
    Migration {
        version: 20161122163057,
        sql: "DROP INDEX  \"index_notifications_on_account_id\"; DROP INDEX  \"index_settings_on_target_type_and_target_id\"; DROP INDEX  \"index_statuses_tags_on_tag_id\"",
    },
    Migration {
        version: 20161123093447,
        sql: "ALTER TABLE \"statuses\" ADD \"sensitive\" boolean DEFAULT FALSE",
    },
    Migration {
        version: 20161128103007,
        sql: "CREATE TABLE \"subscriptions\" (\"id\" serial NOT NULL PRIMARY KEY, \"callback_url\" character varying DEFAULT '' NOT NULL, \"secret\" character varying, \"expires_at\" timestamp DEFAULT NULL, \"confirmed\" boolean DEFAULT FALSE NOT NULL, \"account_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_subscriptions_on_callback_url_and_account_id\" ON \"subscriptions\" (\"callback_url\", \"account_id\")",
    },
    Migration {
        version: 20161130142058,
        sql: "ALTER TABLE \"subscriptions\" ADD \"last_successful_delivery_at\" timestamp DEFAULT NULL",
    },
    Migration {
        version: 20161130185319,
        sql: "ALTER TABLE \"statuses\" ADD \"visibility\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20161202132159,
        sql: "ALTER TABLE \"statuses\" ADD \"in_reply_to_account_id\" integer DEFAULT NULL; UPDATE statuses AS child SET in_reply_to_account_id = parent.account_id, updated_at = CURRENT_TIMESTAMP FROM statuses AS parent WHERE child.in_reply_to_id = parent.id",
    },
    Migration {
        version: 20161203164520,
        sql: "ALTER TABLE \"notifications\" ADD \"from_account_id\" integer; UPDATE notifications SET from_account_id = (SELECT statuses.account_id FROM notifications AS notifications1 INNER JOIN statuses ON notifications1.activity_id = statuses.id WHERE notifications1.activity_type = 'Status' AND notifications1.id = notifications.id) WHERE from_account_id IS NULL AND activity_type = 'Status'; UPDATE notifications SET from_account_id = (SELECT statuses.account_id FROM notifications AS notifications1 INNER JOIN mentions ON notifications1.activity_id = mentions.id INNER JOIN statuses ON mentions.status_id = statuses.id WHERE notifications1.activity_type = 'Mention' AND notifications1.id = notifications.id) WHERE from_account_id IS NULL AND activity_type = 'Mention'; UPDATE notifications SET from_account_id = (SELECT favourites.account_id FROM notifications AS notifications1 INNER JOIN favourites ON notifications1.activity_id = favourites.id WHERE notifications1.activity_type = 'Favourite' AND notifications1.id = notifications.id) WHERE from_account_id IS NULL AND activity_type = 'Favourite'; UPDATE notifications SET from_account_id = (SELECT follows.account_id FROM notifications AS notifications1 INNER JOIN follows ON notifications1.activity_id = follows.id WHERE notifications1.activity_type = 'Follow' AND notifications1.id = notifications.id) WHERE from_account_id IS NULL AND activity_type = 'Follow'",
    },
    Migration {
        version: 20161205214545,
        sql: "ALTER TABLE \"accounts\" ADD \"suspended\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20161221152630,
        sql: "ALTER TABLE \"stream_entries\" ADD \"hidden\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20161222201034,
        sql: "ALTER TABLE \"accounts\" ADD \"locked\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20161222204147,
        sql: "CREATE TABLE \"follow_requests\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"target_account_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_follow_requests_on_account_id_and_target_account_id\" ON \"follow_requests\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20170105224407,
        sql: "ALTER TABLE \"media_attachments\" ADD \"shortcode\" character varying DEFAULT NULL; CREATE UNIQUE INDEX \"index_media_attachments_on_shortcode\" ON \"media_attachments\" (\"shortcode\"); UPDATE media_attachments SET shortcode = id WHERE remote_url = ''",
    },
    Migration {
        version: 20170109120109,
        sql: "CREATE TABLE \"web_settings\" (\"id\" serial NOT NULL PRIMARY KEY, \"user_id\" integer, \"data\" json, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_web_settings_on_user_id\" ON \"web_settings\" (\"user_id\")",
    },
    Migration {
        version: 20170112154826,
        sql: "DROP INDEX  \"index_settings_on_target_type_and_target_id_and_var\"; ALTER TABLE \"settings\" RENAME COLUMN \"target_id\" TO \"thing_id\"; ALTER TABLE \"settings\" RENAME COLUMN \"target_type\" TO \"thing_type\"; ALTER TABLE \"settings\" ALTER COLUMN \"thing_id\" TYPE integer, ALTER COLUMN \"thing_id\" DROP DEFAULT, ALTER COLUMN \"thing_id\" DROP NOT NULL, ALTER COLUMN \"thing_type\" TYPE character varying, ALTER COLUMN \"thing_type\" DROP DEFAULT, ALTER COLUMN \"thing_type\" DROP NOT NULL; CREATE UNIQUE INDEX \"index_settings_on_thing_type_and_thing_id_and_var\" ON \"settings\" (\"thing_type\", \"thing_id\", \"var\")",
    },
    Migration {
        version: 20170114194937,
        sql: "ALTER TABLE \"statuses\" ADD \"application_id\" int",
    },
    Migration {
        version: 20170114203041,
        sql: "ALTER TABLE \"oauth_applications\" ADD \"website\" character varying",
    },
    Migration {
        version: 20170119214911,
        sql: "CREATE TABLE \"preview_cards\" (\"id\" serial NOT NULL PRIMARY KEY, \"status_id\" integer, \"url\" character varying DEFAULT '' NOT NULL, \"title\" character varying, \"description\" character varying, \"image_file_name\" character varying, \"image_content_type\" character varying, \"image_file_size\" bigint, \"image_updated_at\" timestamp, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_preview_cards_on_status_id\" ON \"preview_cards\" (\"status_id\")",
    },
    Migration {
        version: 20170123162658,
        sql: "ALTER TABLE \"domain_blocks\" ADD \"severity\" integer DEFAULT 0",
    },
    Migration {
        version: 20170123203248,
        sql: "ALTER TABLE \"domain_blocks\" ADD \"reject_media\" boolean",
    },
    Migration {
        version: 20170125145934,
        sql: "ALTER TABLE \"statuses\" ADD \"spoiler_text\" text DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20170127165745,
        sql: "ALTER TABLE \"users\" ADD \"encrypted_otp_secret\" character varying, ADD \"encrypted_otp_secret_iv\" character varying, ADD \"encrypted_otp_secret_salt\" character varying, ADD \"consumed_timestep\" integer, ADD \"otp_required_for_login\" boolean",
    },
    Migration {
        version: 20170205175257,
        sql: "DROP TABLE IF EXISTS devices",
    },
    Migration {
        version: 20170209184350,
        sql: "ALTER TABLE \"statuses\" ADD \"reply\" boolean DEFAULT FALSE; UPDATE statuses SET reply = (in_reply_to_id IS NOT NULL)",
    },
    Migration {
        version: 20170214110202,
        sql: "CREATE TABLE \"reports\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"target_account_id\" integer NOT NULL, \"status_ids\" integer[] DEFAULT '{}' NOT NULL, \"comment\" text DEFAULT '' NOT NULL, \"action_taken\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20170217012631,
        sql: "ALTER TABLE \"statuses\" ADD CONSTRAINT \"fk_rails_256483a9ab\"\nFOREIGN KEY (\"reblog_of_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20170301222600,
        sql: "CREATE TABLE \"mutes\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"target_account_id\" integer NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_mutes_on_account_id_and_target_account_id\" ON \"mutes\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20170303212857,
        sql: "ALTER TABLE \"users\" ADD \"last_emailed_at\" timestamp DEFAULT NULL",
    },
    Migration {
        version: 20170304202101,
        sql: "ALTER TABLE \"media_attachments\" ADD \"type\" integer DEFAULT 0 NOT NULL; UPDATE media_attachments SET type = 0 WHERE file_content_type IN ('image/jpeg', 'image/png', 'image/gif'); UPDATE media_attachments SET type = 2 WHERE file_content_type IN ('video/webm', 'video/mp4')",
    },
    Migration {
        version: 20170317193015,
        sql: "CREATE INDEX search_index ON accounts USING gin( ( setweight(to_tsvector('simple', accounts.display_name), 'A') || setweight(to_tsvector('simple', accounts.username), 'B') || setweight(to_tsvector('simple', coalesce(accounts.domain, '')), 'C') ) )",
    },
    Migration {
        version: 20170318214217,
        sql: "ALTER TABLE \"accounts\" ADD \"header_remote_url\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20170322021028,
        sql: "CREATE INDEX index_accounts_on_username_and_domain_lower ON accounts (lower(username), lower(domain))",
    },
    Migration {
        version: 20170322143850,
        sql: "ALTER TABLE \"statuses\" ALTER COLUMN \"id\" TYPE bigint, ALTER COLUMN \"reblog_of_id\" TYPE bigint, ALTER COLUMN \"in_reply_to_id\" TYPE bigint; ALTER TABLE \"media_attachments\" ALTER COLUMN \"status_id\" TYPE bigint; ALTER TABLE \"mentions\" ALTER COLUMN \"status_id\" TYPE bigint; ALTER TABLE \"notifications\" ALTER COLUMN \"activity_id\" TYPE bigint; ALTER TABLE \"preview_cards\" ALTER COLUMN \"status_id\" TYPE bigint; ALTER TABLE \"reports\" ALTER COLUMN \"status_ids\" TYPE bigint[]; ALTER TABLE \"statuses_tags\" ALTER COLUMN \"status_id\" TYPE bigint; ALTER TABLE \"stream_entries\" ALTER COLUMN \"activity_id\" TYPE bigint",
    },
    Migration {
        version: 20170322162804,
        sql: "CREATE INDEX hashtag_search_index ON tags USING gin(to_tsvector('simple', tags.name))",
    },
    Migration {
        version: 20170330021336,
        sql: "ALTER TABLE \"statuses\" ADD \"favourites_count\" integer DEFAULT 0 NOT NULL, ADD \"reblogs_count\" integer DEFAULT 0 NOT NULL; ALTER TABLE \"accounts\" ADD \"statuses_count\" integer DEFAULT 0 NOT NULL, ADD \"followers_count\" integer DEFAULT 0 NOT NULL, ADD \"following_count\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20170330163835,
        sql: "CREATE TABLE \"imports\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"type\" integer NOT NULL, \"approved\" boolean, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20170330164118,
        sql: "ALTER TABLE \"imports\" ADD \"data_file_name\" character varying; ALTER TABLE \"imports\" ADD \"data_content_type\" character varying; ALTER TABLE \"imports\" ADD \"data_file_size\" integer; ALTER TABLE \"imports\" ADD \"data_updated_at\" timestamp",
    },
    Migration {
        version: 20170403172249,
        sql: "ALTER TABLE \"reports\" ADD \"action_taken_by_account_id\" integer",
    },
    Migration {
        version: 20170405112956,
        sql: "CREATE INDEX \"index_mentions_on_status_id\" ON \"mentions\" (\"status_id\")",
    },
    Migration {
        version: 20170406215816,
        sql: "CREATE INDEX \"index_notifications_on_activity_id_and_activity_type\" ON \"notifications\" (\"activity_id\", \"activity_type\"); CREATE INDEX \"index_accounts_on_url\" ON \"accounts\" (\"url\"); CREATE INDEX \"index_favourites_on_status_id\" ON \"favourites\" (\"status_id\")",
    },
    Migration {
        version: 20170409170753,
        sql: "ALTER TABLE \"accounts\" ADD \"last_webfingered_at\" timestamp",
    },
    Migration {
        version: 20170414080609,
        sql: "ALTER TABLE \"users\" ADD \"otp_backup_codes\" character varying[]",
    },
    Migration {
        version: 20170414132105,
        sql: "ALTER TABLE \"statuses\" ADD \"language\" character varying DEFAULT 'en' NOT NULL",
    },
    Migration {
        version: 20170418160728,
        sql: "CREATE INDEX \"index_reports_on_account_id\" ON \"reports\" (\"account_id\"); CREATE INDEX \"index_reports_on_target_account_id\" ON \"reports\" (\"target_account_id\")",
    },
    Migration {
        version: 20170423005413,
        sql: "ALTER TABLE \"users\" ADD \"allowed_languages\" character varying[] DEFAULT '{}' NOT NULL; CREATE INDEX \"index_users_on_allowed_languages\" ON \"users\" USING gin (\"allowed_languages\")",
    },
    Migration {
        version: 20170424003227,
        sql: "CREATE TABLE \"account_domain_blocks\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer, \"domain\" character varying, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_account_domain_blocks_on_account_id_and_domain\" ON \"account_domain_blocks\" (\"account_id\", \"domain\")",
    },
    Migration {
        version: 20170424112722,
        sql: "CREATE INDEX \"index_statuses_tags_on_status_id\" ON \"statuses_tags\" (\"status_id\")",
    },
    Migration {
        version: 20170425131920,
        sql: "ALTER TABLE \"media_attachments\" ADD \"file_meta\" json",
    },
    Migration {
        version: 20170425202925,
        sql: "ALTER TABLE \"preview_cards\" ADD \"type\" integer DEFAULT 0 NOT NULL, ADD \"html\" text DEFAULT '' NOT NULL, ADD \"author_name\" character varying DEFAULT '' NOT NULL, ADD \"author_url\" character varying DEFAULT '' NOT NULL, ADD \"provider_name\" character varying DEFAULT '' NOT NULL, ADD \"provider_url\" character varying DEFAULT '' NOT NULL, ADD \"width\" integer DEFAULT 0 NOT NULL, ADD \"height\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20170427011934,
        sql: "ALTER TABLE \"oauth_applications\" ADD \"owner_id\" integer, ADD \"owner_type\" character varying; CREATE INDEX \"index_oauth_applications_on_owner_id_and_owner_type\" ON \"oauth_applications\" (\"owner_id\", \"owner_type\"); ALTER TABLE \"oauth_applications\" ADD CONSTRAINT \"fk_rails_cc886e315a\"\nFOREIGN KEY (\"owner_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20170506235850,
        sql: "CREATE TABLE \"conversations\" (\"id\" bigserial NOT NULL PRIMARY KEY, \"uri\" character varying DEFAULT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_conversations_on_uri\" ON \"conversations\" (\"uri\")",
    },
    Migration {
        version: 20170507000211,
        sql: "ALTER TABLE \"statuses\" ADD \"conversation_id\" bigint DEFAULT NULL; CREATE INDEX \"index_statuses_on_conversation_id\" ON \"statuses\" (\"conversation_id\")",
    },
    Migration {
        version: 20170507141759,
        sql: "CREATE UNIQUE INDEX \"index_subscriptions_on_account_id_and_callback_url\" ON \"subscriptions\" (\"account_id\", \"callback_url\"); DROP INDEX  \"index_subscriptions_on_callback_url_and_account_id\"",
    },
    Migration {
        version: 20170508230434,
        sql: "CREATE TABLE \"conversation_mutes\" (\"id\" serial NOT NULL PRIMARY KEY, \"account_id\" integer NOT NULL, \"conversation_id\" bigint NOT NULL); CREATE UNIQUE INDEX \"index_conversation_mutes_on_account_id_and_conversation_id\" ON \"conversation_mutes\" (\"account_id\", \"conversation_id\")",
    },
    Migration {
        version: 20170516072309,
        sql: "CREATE INDEX \"index_accounts_on_uri\" ON \"accounts\" (\"uri\")",
    },
    Migration {
        version: 20170520145338,
        sql: "DROP INDEX  \"index_users_on_allowed_languages\"; ALTER TABLE \"users\" DROP COLUMN \"allowed_languages\", ADD \"filtered_languages\" character varying[] DEFAULT '{}' NOT NULL; CREATE INDEX \"index_users_on_filtered_languages\" ON \"users\" USING gin (\"filtered_languages\")",
    },
    Migration {
        version: 20170601210557,
        sql: "CREATE INDEX \"index_media_attachments_on_account_id\" ON \"media_attachments\" (\"account_id\")",
    },
    Migration {
        version: 20170604144747,
        sql: "ALTER TABLE \"statuses\" ADD CONSTRAINT \"fk_rails_1a7bc3aca9\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"statuses\" ADD CONSTRAINT \"fk_rails_5904f5f441\"\nFOREIGN KEY (\"in_reply_to_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL; ALTER TABLE \"statuses\" ADD CONSTRAINT \"fk_rails_94a6f70399\"\nFOREIGN KEY (\"in_reply_to_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE SET NULL; ALTER TABLE \"account_domain_blocks\" ADD CONSTRAINT \"fk_rails_8da10d9564\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"conversation_mutes\" ADD CONSTRAINT \"fk_rails_69510c1b77\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"conversation_mutes\" ADD CONSTRAINT \"fk_rails_5ab139311f\"\nFOREIGN KEY (\"conversation_id\")\n  REFERENCES \"conversations\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"favourites\" ADD CONSTRAINT \"fk_rails_0763833708\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"favourites\" ADD CONSTRAINT \"fk_rails_1d7900c97d\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"blocks\" ADD CONSTRAINT \"fk_rails_93fa0ef60e\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"blocks\" ADD CONSTRAINT \"fk_rails_009e331529\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"follow_requests\" ADD CONSTRAINT \"fk_rails_0af6523f3c\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"follow_requests\" ADD CONSTRAINT \"fk_rails_972b9f1173\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"follows\" ADD CONSTRAINT \"fk_rails_f59577ad9d\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"follows\" ADD CONSTRAINT \"fk_rails_ac4936d17b\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"mutes\" ADD CONSTRAINT \"fk_rails_cb49248c07\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"mutes\" ADD CONSTRAINT \"fk_rails_802b245a68\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"imports\" ADD CONSTRAINT \"fk_rails_138d41de18\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"media_attachments\" ADD CONSTRAINT \"fk_rails_2d19cca08b\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL; ALTER TABLE \"media_attachments\" ADD CONSTRAINT \"fk_rails_3ec0cfdd70\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE SET NULL; ALTER TABLE \"mentions\" ADD CONSTRAINT \"fk_rails_3130ff6a8f\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"mentions\" ADD CONSTRAINT \"fk_rails_59edbe2887\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"notifications\" ADD CONSTRAINT \"fk_rails_1c0a19e3ee\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"notifications\" ADD CONSTRAINT \"fk_rails_a9df2835a1\"\nFOREIGN KEY (\"from_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"preview_cards\" ADD CONSTRAINT \"fk_rails_e0cd3ac7fe\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"reports\" ADD CONSTRAINT \"fk_rails_126d07513e\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"reports\" ADD CONSTRAINT \"fk_rails_66528197fd\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"reports\" ADD CONSTRAINT \"fk_rails_e8e172880e\"\nFOREIGN KEY (\"action_taken_by_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL; ALTER TABLE \"statuses_tags\" ADD CONSTRAINT \"fk_rails_df0fe11427\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"statuses_tags\" ADD CONSTRAINT \"fk_rails_623fc2c83d\"\nFOREIGN KEY (\"tag_id\")\n  REFERENCES \"tags\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"stream_entries\" ADD CONSTRAINT \"fk_rails_9f7d3aa7ef\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"subscriptions\" ADD CONSTRAINT \"fk_rails_eb0e3ffd90\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"users\" ADD CONSTRAINT \"fk_rails_61ac11da2b\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"web_settings\" ADD CONSTRAINT \"fk_rails_550a4959e4\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"oauth_access_grants\" ADD CONSTRAINT \"fk_rails_330c32d8d9\"\nFOREIGN KEY (\"resource_owner_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"oauth_access_grants\" ADD CONSTRAINT \"fk_rails_b4b53e07b8\"\nFOREIGN KEY (\"application_id\")\n  REFERENCES \"oauth_applications\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"oauth_access_tokens\" ADD CONSTRAINT \"fk_rails_ee63f25419\"\nFOREIGN KEY (\"resource_owner_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"oauth_access_tokens\" ADD CONSTRAINT \"fk_rails_732cb83ab7\"\nFOREIGN KEY (\"application_id\")\n  REFERENCES \"oauth_applications\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20170606113804,
        sql: "DROP INDEX  \"hashtag_search_index\"; CREATE INDEX hashtag_search_index ON tags (name text_pattern_ops)",
    },
    Migration {
        version: 20170609145826,
        sql: "ALTER TABLE \"statuses\" ALTER COLUMN \"language\" TYPE character varying; ALTER TABLE \"statuses\" ALTER COLUMN \"language\" DROP DEFAULT; ALTER TABLE \"statuses\" ALTER COLUMN \"language\" DROP NOT NULL",
    },
    Migration {
        version: 20170610000000,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_account_id_id\" ON \"statuses\" (\"account_id\", \"id\"); DROP INDEX CONCURRENTLY \"index_statuses_on_account_id\"",
    },
    Migration {
        version: 20170623152212,
        sql: "CREATE TABLE \"session_activations\" (\"id\" bigserial primary key, \"user_id\" integer NOT NULL, \"session_id\" character varying NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_session_activations_on_user_id\" ON \"session_activations\" (\"user_id\"); CREATE UNIQUE INDEX \"index_session_activations_on_session_id\" ON \"session_activations\" (\"session_id\")",
    },
    Migration {
        version: 20170624134742,
        sql: "ALTER TABLE \"session_activations\" ADD \"user_agent\" character varying DEFAULT '' NOT NULL, ADD \"ip\" inet; ALTER TABLE \"session_activations\" ADD CONSTRAINT \"fk_rails_dd343c7f5b\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20170625140443,
        sql: "ALTER TABLE \"session_activations\" ADD \"access_token_id\" integer; ALTER TABLE \"session_activations\" ADD CONSTRAINT \"fk_rails_a0d14b4784\"\nFOREIGN KEY (\"access_token_id\")\n  REFERENCES \"oauth_access_tokens\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20170711225116,
        sql: "ALTER TABLE \"domain_blocks\" ALTER COLUMN \"reject_media\" SET DEFAULT FALSE; UPDATE \"domain_blocks\" SET \"reject_media\"=FALSE WHERE \"reject_media\" IS NULL; ALTER TABLE \"domain_blocks\" ALTER COLUMN \"reject_media\" SET NOT NULL; ALTER TABLE \"imports\" ALTER COLUMN \"approved\" SET DEFAULT FALSE; UPDATE \"imports\" SET \"approved\"=FALSE WHERE \"approved\" IS NULL; ALTER TABLE \"imports\" ALTER COLUMN \"approved\" SET NOT NULL; UPDATE \"statuses\" SET \"sensitive\"=FALSE WHERE \"sensitive\" IS NULL; ALTER TABLE \"statuses\" ALTER COLUMN \"sensitive\" SET NOT NULL; UPDATE \"statuses\" SET \"reply\"=FALSE WHERE \"reply\" IS NULL; ALTER TABLE \"statuses\" ALTER COLUMN \"reply\" SET NOT NULL; UPDATE \"users\" SET \"admin\"=FALSE WHERE \"admin\" IS NULL; ALTER TABLE \"users\" ALTER COLUMN \"admin\" SET NOT NULL; ALTER TABLE \"users\" ALTER COLUMN \"otp_required_for_login\" SET DEFAULT FALSE; UPDATE \"users\" SET \"otp_required_for_login\"=FALSE WHERE \"otp_required_for_login\" IS NULL; ALTER TABLE \"users\" ALTER COLUMN \"otp_required_for_login\" SET NOT NULL",
    },
    Migration {
        version: 20170713112503,
        sql: "DROP INDEX  \"hashtag_search_index\"; CREATE INDEX hashtag_search_index ON tags (lower(name) text_pattern_ops)",
    },
    Migration {
        version: 20170713175513,
        sql: "CREATE TABLE \"web_push_subscriptions\" (\"id\" bigserial primary key, \"endpoint\" character varying NOT NULL, \"key_p256dh\" character varying NOT NULL, \"key_auth\" character varying NOT NULL, \"data\" json, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20170713190709,
        sql: "ALTER TABLE \"session_activations\" ADD \"web_push_subscription_id\" integer",
    },
    Migration {
        version: 20170714184731,
        sql: "ALTER TABLE \"subscriptions\" ADD \"domain\" character varying",
    },
    Migration {
        version: 20170716191202,
        sql: "ALTER TABLE \"mutes\" ADD \"hide_notifications\" boolean DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20170718211102,
        sql: "ALTER TABLE \"accounts\" ADD \"inbox_url\" character varying DEFAULT '' NOT NULL, ADD \"outbox_url\" character varying DEFAULT '' NOT NULL, ADD \"shared_inbox_url\" character varying DEFAULT '' NOT NULL, ADD \"followers_url\" character varying DEFAULT '' NOT NULL, ADD \"protocol\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20170720000000,
        sql: "CREATE INDEX \"index_favourites_on_account_id_and_id\" ON \"favourites\" (\"account_id\", \"id\")",
    },
    Migration {
        version: 20170823162448,
        sql: "CREATE TABLE \"status_pins\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"status_id\" bigint NOT NULL, CONSTRAINT \"fk_rails_c3470a9de3\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_65c05552f1\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_status_pins_on_account_id\" ON \"status_pins\" (\"account_id\"); CREATE INDEX \"index_status_pins_on_status_id\" ON \"status_pins\" (\"status_id\"); CREATE UNIQUE INDEX \"index_status_pins_on_account_id_and_status_id\" ON \"status_pins\" (\"account_id\", \"status_id\")",
    },
    Migration {
        version: 20170824103029,
        sql: "ALTER TABLE \"status_pins\" ADD \"created_at\" timestamp DEFAULT CURRENT_TIMESTAMP NOT NULL, ADD \"updated_at\" timestamp DEFAULT CURRENT_TIMESTAMP NOT NULL",
    },
    Migration {
        version: 20170829215220,
        sql: "DROP INDEX  \"index_status_pins_on_account_id\"; DROP INDEX  \"index_status_pins_on_status_id\"",
    },
    Migration {
        version: 20170901141119,
        sql: "ALTER TABLE \"preview_cards\" RENAME TO \"deprecated_preview_cards\"; ALTER INDEX \"preview_cards_pkey\" RENAME TO \"deprecated_preview_cards_pkey\"; ALTER TABLE \"public\".\"preview_cards_id_seq\" RENAME TO \"deprecated_preview_cards_id_seq\"; ALTER INDEX \"index_preview_cards_on_status_id\" RENAME TO \"index_deprecated_preview_cards_on_status_id\"; CREATE TABLE \"preview_cards\" (\"id\" bigserial primary key, \"url\" character varying DEFAULT '' NOT NULL, \"title\" character varying DEFAULT '' NOT NULL, \"description\" character varying DEFAULT '' NOT NULL, \"image_file_name\" character varying, \"image_content_type\" character varying, \"image_file_size\" integer, \"image_updated_at\" timestamp, \"type\" integer DEFAULT 0 NOT NULL, \"html\" text DEFAULT '' NOT NULL, \"author_name\" character varying DEFAULT '' NOT NULL, \"author_url\" character varying DEFAULT '' NOT NULL, \"provider_name\" character varying DEFAULT '' NOT NULL, \"provider_url\" character varying DEFAULT '' NOT NULL, \"width\" integer DEFAULT 0 NOT NULL, \"height\" integer DEFAULT 0 NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_preview_cards_on_url\" ON \"preview_cards\" (\"url\")",
    },
    Migration {
        version: 20170901142658,
        sql: "CREATE TABLE \"preview_cards_statuses\" (\"preview_card_id\" bigint NOT NULL, \"status_id\" bigint NOT NULL); CREATE INDEX \"index_preview_cards_statuses_on_status_id_and_preview_card_id\" ON \"preview_cards_statuses\" (\"status_id\", \"preview_card_id\")",
    },
    Migration {
        version: 20170905044538,
        sql: "CREATE INDEX \"index_notifications_on_id_and_account_id_and_activity_type\" ON \"notifications\" (\"id\" DESC, \"account_id\", \"activity_type\")",
    },
    Migration {
        version: 20170905165803,
        sql: "ALTER TABLE \"statuses\" ADD \"local\" boolean DEFAULT NULL",
    },
    Migration {
        version: 20170913000752,
        sql: "CREATE TABLE \"site_uploads\" (\"id\" bigserial primary key, \"var\" character varying DEFAULT '' NOT NULL, \"file_file_name\" character varying, \"file_content_type\" character varying, \"file_file_size\" integer, \"file_updated_at\" timestamp, \"meta\" json, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_site_uploads_on_var\" ON \"site_uploads\" (\"var\")",
    },
    Migration {
        version: 20170917153509,
        sql: "CREATE TABLE \"custom_emojis\" (\"id\" bigserial primary key, \"shortcode\" character varying DEFAULT '' NOT NULL, \"domain\" character varying, \"image_file_name\" character varying, \"image_content_type\" character varying, \"image_file_size\" integer, \"image_updated_at\" timestamp, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_custom_emojis_on_shortcode_and_domain\" ON \"custom_emojis\" (\"shortcode\", \"domain\")",
    },
    Migration {
        version: 20170918125918,
        sql: "ALTER TABLE \"session_activations\" ADD \"access_token_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_8248d18fc89b()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"access_token_id_cm\" := NEW.\"access_token_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_8248d18fc89b\nBEFORE INSERT OR UPDATE\nON \"session_activations\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_8248d18fc89b(); UPDATE \"session_activations\" SET \"access_token_id_cm\" = \"session_activations\".\"access_token_id\"; ALTER TABLE session_activations\nADD CONSTRAINT fk_6fd14ced06\nFOREIGN KEY (access_token_id_cm)\nREFERENCES oauth_access_tokens (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE session_activations VALIDATE CONSTRAINT fk_6fd14ced06; DROP TRIGGER IF EXISTS trigger_8248d18fc89b ON session_activations; DROP FUNCTION IF EXISTS trigger_8248d18fc89b(); ALTER TABLE \"session_activations\" DROP COLUMN \"access_token_id\"; ALTER TABLE \"session_activations\" RENAME COLUMN \"access_token_id_cm\" TO \"access_token_id\"; ALTER TABLE session_activations RENAME CONSTRAINT fk_6fd14ced06 TO fk_957e5bda89; ALTER TABLE \"users\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_b3c4415a75a8()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_b3c4415a75a8\nBEFORE INSERT OR UPDATE\nON \"users\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_b3c4415a75a8(); UPDATE \"users\" SET \"account_id_cm\" = \"users\".\"account_id\"; ALTER TABLE \"users\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_users_on_account_id_cm\" ON \"users\" USING btree (\"account_id_cm\"); ALTER TABLE users\nADD CONSTRAINT fk_1fe6b879d5\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE users VALIDATE CONSTRAINT fk_1fe6b879d5; DROP TRIGGER IF EXISTS trigger_b3c4415a75a8 ON users; DROP FUNCTION IF EXISTS trigger_b3c4415a75a8(); ALTER TABLE \"users\" DROP COLUMN \"account_id\"; ALTER TABLE \"users\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_users_on_account_id_cm\" RENAME TO \"index_users_on_account_id\"; ALTER TABLE users RENAME CONSTRAINT fk_1fe6b879d5 TO fk_50500f500d; ALTER TABLE \"mutes\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_607757bbfb7f()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_607757bbfb7f\nBEFORE INSERT OR UPDATE\nON \"mutes\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_607757bbfb7f(); UPDATE \"mutes\" SET \"account_id_cm\" = \"mutes\".\"account_id\"; ALTER TABLE \"mutes\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_mutes_on_account_id_and_target_account_id_cm\" ON \"mutes\" USING btree (\"account_id_cm\", \"target_account_id\"); ALTER TABLE mutes\nADD CONSTRAINT fk_6c9679a6e9\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE mutes VALIDATE CONSTRAINT fk_6c9679a6e9; DROP TRIGGER IF EXISTS trigger_607757bbfb7f ON mutes; DROP FUNCTION IF EXISTS trigger_607757bbfb7f(); ALTER TABLE \"mutes\" DROP COLUMN \"account_id\"; ALTER TABLE \"mutes\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_mutes_on_account_id_and_target_account_id_cm\" RENAME TO \"index_mutes_on_account_id_and_target_account_id\"; ALTER TABLE mutes RENAME CONSTRAINT fk_6c9679a6e9 TO fk_b8d8daf315; ALTER TABLE \"follow_requests\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_cf638abed897()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_cf638abed897\nBEFORE INSERT OR UPDATE\nON \"follow_requests\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_cf638abed897(); UPDATE \"follow_requests\" SET \"account_id_cm\" = \"follow_requests\".\"account_id\"; ALTER TABLE \"follow_requests\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_follow_requests_on_account_id_and_target_account_id_cm\" ON \"follow_requests\" USING btree (\"account_id_cm\", \"target_account_id\"); ALTER TABLE follow_requests\nADD CONSTRAINT fk_f4c52f4b15\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follow_requests VALIDATE CONSTRAINT fk_f4c52f4b15; DROP TRIGGER IF EXISTS trigger_cf638abed897 ON follow_requests; DROP FUNCTION IF EXISTS trigger_cf638abed897(); ALTER TABLE \"follow_requests\" DROP COLUMN \"account_id\"; ALTER TABLE \"follow_requests\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_follow_requests_on_account_id_and_target_account_id_cm\" RENAME TO \"index_follow_requests_on_account_id_and_target_account_id\"; ALTER TABLE follow_requests RENAME CONSTRAINT fk_f4c52f4b15 TO fk_76d644b0e7; ALTER TABLE \"notifications\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_049eb02bc975()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_049eb02bc975\nBEFORE INSERT OR UPDATE\nON \"notifications\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_049eb02bc975(); UPDATE \"notifications\" SET \"account_id_cm\" = \"notifications\".\"account_id\"; CREATE UNIQUE INDEX CONCURRENTLY \"account_activity_cm\" ON \"notifications\" USING btree (\"account_id_cm\", \"activity_id\", \"activity_type\"); CREATE INDEX CONCURRENTLY \"index_notifications_on_id_and_account_id_and_activity_type_cm\" ON \"notifications\" USING btree (\"id\" DESC, \"account_id_cm\", \"activity_type\"); ALTER TABLE notifications\nADD CONSTRAINT fk_9cb45b0460\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE notifications VALIDATE CONSTRAINT fk_9cb45b0460; DROP TRIGGER IF EXISTS trigger_049eb02bc975 ON notifications; DROP FUNCTION IF EXISTS trigger_049eb02bc975(); ALTER TABLE \"notifications\" DROP COLUMN \"account_id\"; ALTER TABLE \"notifications\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"account_activity_cm\" RENAME TO \"account_activity\"; ALTER INDEX \"index_notifications_on_id_and_account_id_and_activity_type_cm\" RENAME TO \"index_notifications_on_id_and_account_id_and_activity_type\"; ALTER TABLE notifications RENAME CONSTRAINT fk_9cb45b0460 TO fk_c141c8ee55; ALTER TABLE \"mentions\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_275611d8d1e1()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_275611d8d1e1\nBEFORE INSERT OR UPDATE\nON \"mentions\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_275611d8d1e1(); UPDATE \"mentions\" SET \"account_id_cm\" = \"mentions\".\"account_id\"; CREATE UNIQUE INDEX CONCURRENTLY \"index_mentions_on_account_id_and_status_id_cm\" ON \"mentions\" USING btree (\"account_id_cm\", \"status_id\"); ALTER TABLE mentions\nADD CONSTRAINT fk_efa4c9cc09\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE mentions VALIDATE CONSTRAINT fk_efa4c9cc09; DROP TRIGGER IF EXISTS trigger_275611d8d1e1 ON mentions; DROP FUNCTION IF EXISTS trigger_275611d8d1e1(); ALTER TABLE \"mentions\" DROP COLUMN \"account_id\"; ALTER TABLE \"mentions\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_mentions_on_account_id_and_status_id_cm\" RENAME TO \"index_mentions_on_account_id_and_status_id\"; ALTER TABLE mentions RENAME CONSTRAINT fk_efa4c9cc09 TO fk_970d43f9d1; ALTER TABLE \"stream_entries\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_3032f716b23c()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_3032f716b23c\nBEFORE INSERT OR UPDATE\nON \"stream_entries\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_3032f716b23c(); UPDATE \"stream_entries\" SET \"account_id_cm\" = \"stream_entries\".\"account_id\"; CREATE INDEX CONCURRENTLY \"index_stream_entries_on_account_id_cm\" ON \"stream_entries\" USING btree (\"account_id_cm\"); ALTER TABLE stream_entries\nADD CONSTRAINT fk_5c7281fa40\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE stream_entries VALIDATE CONSTRAINT fk_5c7281fa40; DROP TRIGGER IF EXISTS trigger_3032f716b23c ON stream_entries; DROP FUNCTION IF EXISTS trigger_3032f716b23c(); ALTER TABLE \"stream_entries\" DROP COLUMN \"account_id\"; ALTER TABLE \"stream_entries\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_stream_entries_on_account_id_cm\" RENAME TO \"index_stream_entries_on_account_id\"; ALTER TABLE stream_entries RENAME CONSTRAINT fk_5c7281fa40 TO fk_5659b17554; ALTER TABLE \"imports\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_b13173d5bf7f()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_b13173d5bf7f\nBEFORE INSERT OR UPDATE\nON \"imports\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_b13173d5bf7f(); UPDATE \"imports\" SET \"account_id_cm\" = \"imports\".\"account_id\"; ALTER TABLE \"imports\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; ALTER TABLE imports\nADD CONSTRAINT fk_e9774b3d27\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE imports VALIDATE CONSTRAINT fk_e9774b3d27; DROP TRIGGER IF EXISTS trigger_b13173d5bf7f ON imports; DROP FUNCTION IF EXISTS trigger_b13173d5bf7f(); ALTER TABLE \"imports\" DROP COLUMN \"account_id\"; ALTER TABLE \"imports\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER TABLE imports RENAME CONSTRAINT fk_e9774b3d27 TO fk_6db1b6e408; ALTER TABLE \"favourites\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_c2e9a362f43f()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_c2e9a362f43f\nBEFORE INSERT OR UPDATE\nON \"favourites\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_c2e9a362f43f(); UPDATE \"favourites\" SET \"account_id_cm\" = \"favourites\".\"account_id\"; ALTER TABLE \"favourites\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_favourites_on_account_id_and_id_cm\" ON \"favourites\" USING btree (\"account_id_cm\", \"id\"); CREATE UNIQUE INDEX CONCURRENTLY \"index_favourites_on_account_id_and_status_id_cm\" ON \"favourites\" USING btree (\"account_id_cm\", \"status_id\"); ALTER TABLE favourites\nADD CONSTRAINT fk_59328e6524\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE favourites VALIDATE CONSTRAINT fk_59328e6524; DROP TRIGGER IF EXISTS trigger_c2e9a362f43f ON favourites; DROP FUNCTION IF EXISTS trigger_c2e9a362f43f(); ALTER TABLE \"favourites\" DROP COLUMN \"account_id\"; ALTER TABLE \"favourites\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_favourites_on_account_id_and_id_cm\" RENAME TO \"index_favourites_on_account_id_and_id\"; ALTER INDEX \"index_favourites_on_account_id_and_status_id_cm\" RENAME TO \"index_favourites_on_account_id_and_status_id\"; ALTER TABLE favourites RENAME CONSTRAINT fk_59328e6524 TO fk_5eb6c2b873; ALTER TABLE \"media_attachments\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_9f55a0f13b02()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_9f55a0f13b02\nBEFORE INSERT OR UPDATE\nON \"media_attachments\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_9f55a0f13b02(); UPDATE \"media_attachments\" SET \"account_id_cm\" = \"media_attachments\".\"account_id\"; CREATE INDEX CONCURRENTLY \"index_media_attachments_on_account_id_cm\" ON \"media_attachments\" USING btree (\"account_id_cm\"); ALTER TABLE media_attachments\nADD CONSTRAINT fk_ef0e3ba84b\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE SET NULL\nNOT VALID; ALTER TABLE media_attachments VALIDATE CONSTRAINT fk_ef0e3ba84b; DROP TRIGGER IF EXISTS trigger_9f55a0f13b02 ON media_attachments; DROP FUNCTION IF EXISTS trigger_9f55a0f13b02(); ALTER TABLE \"media_attachments\" DROP COLUMN \"account_id\"; ALTER TABLE \"media_attachments\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_media_attachments_on_account_id_cm\" RENAME TO \"index_media_attachments_on_account_id\"; ALTER TABLE media_attachments RENAME CONSTRAINT fk_ef0e3ba84b TO fk_96dd81e81b; ALTER TABLE \"conversation_mutes\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_df3dc493063d()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_df3dc493063d\nBEFORE INSERT OR UPDATE\nON \"conversation_mutes\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_df3dc493063d(); UPDATE \"conversation_mutes\" SET \"account_id_cm\" = \"conversation_mutes\".\"account_id\"; ALTER TABLE \"conversation_mutes\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_conversation_mutes_on_account_id_and_conversation_id_cm\" ON \"conversation_mutes\" USING btree (\"account_id_cm\", \"conversation_id\"); ALTER TABLE conversation_mutes\nADD CONSTRAINT fk_e026880f44\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE conversation_mutes VALIDATE CONSTRAINT fk_e026880f44; DROP TRIGGER IF EXISTS trigger_df3dc493063d ON conversation_mutes; DROP FUNCTION IF EXISTS trigger_df3dc493063d(); ALTER TABLE \"conversation_mutes\" DROP COLUMN \"account_id\"; ALTER TABLE \"conversation_mutes\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_conversation_mutes_on_account_id_and_conversation_id_cm\" RENAME TO \"index_conversation_mutes_on_account_id_and_conversation_id\"; ALTER TABLE conversation_mutes RENAME CONSTRAINT fk_e026880f44 TO fk_225b4212bb; ALTER TABLE \"blocks\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_7909d3f245a9()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_7909d3f245a9\nBEFORE INSERT OR UPDATE\nON \"blocks\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_7909d3f245a9(); UPDATE \"blocks\" SET \"account_id_cm\" = \"blocks\".\"account_id\"; ALTER TABLE \"blocks\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_blocks_on_account_id_and_target_account_id_cm\" ON \"blocks\" USING btree (\"account_id_cm\", \"target_account_id\"); ALTER TABLE blocks\nADD CONSTRAINT fk_355bf641ed\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE blocks VALIDATE CONSTRAINT fk_355bf641ed; DROP TRIGGER IF EXISTS trigger_7909d3f245a9 ON blocks; DROP FUNCTION IF EXISTS trigger_7909d3f245a9(); ALTER TABLE \"blocks\" DROP COLUMN \"account_id\"; ALTER TABLE \"blocks\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_blocks_on_account_id_and_target_account_id_cm\" RENAME TO \"index_blocks_on_account_id_and_target_account_id\"; ALTER TABLE blocks RENAME CONSTRAINT fk_355bf641ed TO fk_4269e03e65; ALTER TABLE \"subscriptions\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_ce8c395b7d07()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_ce8c395b7d07\nBEFORE INSERT OR UPDATE\nON \"subscriptions\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_ce8c395b7d07(); UPDATE \"subscriptions\" SET \"account_id_cm\" = \"subscriptions\".\"account_id\"; ALTER TABLE \"subscriptions\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_subscriptions_on_account_id_and_callback_url_cm\" ON \"subscriptions\" USING btree (\"account_id_cm\", \"callback_url\"); ALTER TABLE subscriptions\nADD CONSTRAINT fk_21ec880d76\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE subscriptions VALIDATE CONSTRAINT fk_21ec880d76; DROP TRIGGER IF EXISTS trigger_ce8c395b7d07 ON subscriptions; DROP FUNCTION IF EXISTS trigger_ce8c395b7d07(); ALTER TABLE \"subscriptions\" DROP COLUMN \"account_id\"; ALTER TABLE \"subscriptions\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_subscriptions_on_account_id_and_callback_url_cm\" RENAME TO \"index_subscriptions_on_account_id_and_callback_url\"; ALTER TABLE subscriptions RENAME CONSTRAINT fk_21ec880d76 TO fk_9847d1cbb5; ALTER TABLE \"statuses\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_53a9a91ac421()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_53a9a91ac421\nBEFORE INSERT OR UPDATE\nON \"statuses\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_53a9a91ac421(); UPDATE \"statuses\" SET \"account_id_cm\" = \"statuses\".\"account_id\"; ALTER TABLE \"statuses\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_statuses_on_account_id_id_cm\" ON \"statuses\" USING btree (\"account_id_cm\", \"id\"); ALTER TABLE statuses\nADD CONSTRAINT fk_cf22092ccc\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE statuses VALIDATE CONSTRAINT fk_cf22092ccc; DROP TRIGGER IF EXISTS trigger_53a9a91ac421 ON statuses; DROP FUNCTION IF EXISTS trigger_53a9a91ac421(); ALTER TABLE \"statuses\" DROP COLUMN \"account_id\"; ALTER TABLE \"statuses\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_statuses_on_account_id_id_cm\" RENAME TO \"index_statuses_on_account_id_id\"; ALTER TABLE statuses RENAME CONSTRAINT fk_cf22092ccc TO fk_9bda1543f7; ALTER TABLE \"follows\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_957ee1085e7d()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_957ee1085e7d\nBEFORE INSERT OR UPDATE\nON \"follows\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_957ee1085e7d(); UPDATE \"follows\" SET \"account_id_cm\" = \"follows\".\"account_id\"; ALTER TABLE \"follows\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_follows_on_account_id_and_target_account_id_cm\" ON \"follows\" USING btree (\"account_id_cm\", \"target_account_id\"); ALTER TABLE follows\nADD CONSTRAINT fk_9eaa402452\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follows VALIDATE CONSTRAINT fk_9eaa402452; DROP TRIGGER IF EXISTS trigger_957ee1085e7d ON follows; DROP FUNCTION IF EXISTS trigger_957ee1085e7d(); ALTER TABLE \"follows\" DROP COLUMN \"account_id\"; ALTER TABLE \"follows\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_follows_on_account_id_and_target_account_id_cm\" RENAME TO \"index_follows_on_account_id_and_target_account_id\"; ALTER TABLE follows RENAME CONSTRAINT fk_9eaa402452 TO fk_32ed1b5560; ALTER TABLE \"account_domain_blocks\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_e3abcc01475f()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_e3abcc01475f\nBEFORE INSERT OR UPDATE\nON \"account_domain_blocks\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_e3abcc01475f(); UPDATE \"account_domain_blocks\" SET \"account_id_cm\" = \"account_domain_blocks\".\"account_id\"; CREATE UNIQUE INDEX CONCURRENTLY \"index_account_domain_blocks_on_account_id_and_domain_cm\" ON \"account_domain_blocks\" USING btree (\"account_id_cm\", \"domain\"); ALTER TABLE account_domain_blocks\nADD CONSTRAINT fk_18e5986e47\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE account_domain_blocks VALIDATE CONSTRAINT fk_18e5986e47; DROP TRIGGER IF EXISTS trigger_e3abcc01475f ON account_domain_blocks; DROP FUNCTION IF EXISTS trigger_e3abcc01475f(); ALTER TABLE \"account_domain_blocks\" DROP COLUMN \"account_id\"; ALTER TABLE \"account_domain_blocks\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_account_domain_blocks_on_account_id_and_domain_cm\" RENAME TO \"index_account_domain_blocks_on_account_id_and_domain\"; ALTER TABLE account_domain_blocks RENAME CONSTRAINT fk_18e5986e47 TO fk_206c6029bd; ALTER TABLE \"reports\" ADD \"account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_4c734720e437()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"account_id_cm\" := NEW.\"account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_4c734720e437\nBEFORE INSERT OR UPDATE\nON \"reports\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_4c734720e437(); UPDATE \"reports\" SET \"account_id_cm\" = \"reports\".\"account_id\"; ALTER TABLE \"reports\" ALTER COLUMN \"account_id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_reports_on_account_id_cm\" ON \"reports\" USING btree (\"account_id_cm\"); ALTER TABLE reports\nADD CONSTRAINT fk_8cf82d5ed2\nFOREIGN KEY (account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE reports VALIDATE CONSTRAINT fk_8cf82d5ed2; DROP TRIGGER IF EXISTS trigger_4c734720e437 ON reports; DROP FUNCTION IF EXISTS trigger_4c734720e437(); ALTER TABLE \"reports\" DROP COLUMN \"account_id\"; ALTER TABLE \"reports\" RENAME COLUMN \"account_id_cm\" TO \"account_id\"; ALTER INDEX \"index_reports_on_account_id_cm\" RENAME TO \"index_reports_on_account_id\"; ALTER TABLE reports RENAME CONSTRAINT fk_8cf82d5ed2 TO fk_4b81f7522c; ALTER TABLE \"reports\" ADD \"action_taken_by_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_9e3913abcd9c()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"action_taken_by_account_id_cm\" := NEW.\"action_taken_by_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_9e3913abcd9c\nBEFORE INSERT OR UPDATE\nON \"reports\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_9e3913abcd9c(); UPDATE \"reports\" SET \"action_taken_by_account_id_cm\" = \"reports\".\"action_taken_by_account_id\"; ALTER TABLE reports\nADD CONSTRAINT fk_f932967c98\nFOREIGN KEY (action_taken_by_account_id_cm)\nREFERENCES accounts (id)\nON DELETE SET NULL\nNOT VALID; ALTER TABLE reports VALIDATE CONSTRAINT fk_f932967c98; DROP TRIGGER IF EXISTS trigger_9e3913abcd9c ON reports; DROP FUNCTION IF EXISTS trigger_9e3913abcd9c(); ALTER TABLE \"reports\" DROP COLUMN \"action_taken_by_account_id\"; ALTER TABLE \"reports\" RENAME COLUMN \"action_taken_by_account_id_cm\" TO \"action_taken_by_account_id\"; ALTER TABLE reports RENAME CONSTRAINT fk_f932967c98 TO fk_bca45b75fd; ALTER TABLE \"oauth_access_tokens\" ADD \"application_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_835756cfd928()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"application_id_cm\" := NEW.\"application_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_835756cfd928\nBEFORE INSERT OR UPDATE\nON \"oauth_access_tokens\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_835756cfd928(); UPDATE \"oauth_access_tokens\" SET \"application_id_cm\" = \"oauth_access_tokens\".\"application_id\"; ALTER TABLE oauth_access_tokens\nADD CONSTRAINT fk_c5fcf1c733\nFOREIGN KEY (application_id_cm)\nREFERENCES oauth_applications (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_tokens VALIDATE CONSTRAINT fk_c5fcf1c733; DROP TRIGGER IF EXISTS trigger_835756cfd928 ON oauth_access_tokens; DROP FUNCTION IF EXISTS trigger_835756cfd928(); ALTER TABLE \"oauth_access_tokens\" DROP COLUMN \"application_id\"; ALTER TABLE \"oauth_access_tokens\" RENAME COLUMN \"application_id_cm\" TO \"application_id\"; ALTER TABLE oauth_access_tokens RENAME CONSTRAINT fk_c5fcf1c733 TO fk_f5fc4c1ee3; ALTER TABLE \"oauth_access_grants\" ADD \"application_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_d1ce2de889da()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"application_id_cm\" := NEW.\"application_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_d1ce2de889da\nBEFORE INSERT OR UPDATE\nON \"oauth_access_grants\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_d1ce2de889da(); UPDATE \"oauth_access_grants\" SET \"application_id_cm\" = \"oauth_access_grants\".\"application_id\"; ALTER TABLE \"oauth_access_grants\" ALTER COLUMN \"application_id_cm\" SET NOT NULL; ALTER TABLE oauth_access_grants\nADD CONSTRAINT fk_5fa1440f7a\nFOREIGN KEY (application_id_cm)\nREFERENCES oauth_applications (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_grants VALIDATE CONSTRAINT fk_5fa1440f7a; DROP TRIGGER IF EXISTS trigger_d1ce2de889da ON oauth_access_grants; DROP FUNCTION IF EXISTS trigger_d1ce2de889da(); ALTER TABLE \"oauth_access_grants\" DROP COLUMN \"application_id\"; ALTER TABLE \"oauth_access_grants\" RENAME COLUMN \"application_id_cm\" TO \"application_id\"; ALTER TABLE oauth_access_grants RENAME CONSTRAINT fk_5fa1440f7a TO fk_34d54b0a33; ALTER TABLE \"statuses\" ADD \"application_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_e096197b1f5a()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"application_id_cm\" := NEW.\"application_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_e096197b1f5a\nBEFORE INSERT OR UPDATE\nON \"statuses\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_e096197b1f5a(); UPDATE \"statuses\" SET \"application_id_cm\" = \"statuses\".\"application_id\"; DROP TRIGGER IF EXISTS trigger_e096197b1f5a ON statuses; DROP FUNCTION IF EXISTS trigger_e096197b1f5a(); ALTER TABLE \"statuses\" DROP COLUMN \"application_id\"; ALTER TABLE \"statuses\" RENAME COLUMN \"application_id_cm\" TO \"application_id\"; ALTER TABLE \"notifications\" ADD \"from_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_c252549a4eb1()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"from_account_id_cm\" := NEW.\"from_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_c252549a4eb1\nBEFORE INSERT OR UPDATE\nON \"notifications\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_c252549a4eb1(); UPDATE \"notifications\" SET \"from_account_id_cm\" = \"notifications\".\"from_account_id\"; ALTER TABLE notifications\nADD CONSTRAINT fk_5f8000766e\nFOREIGN KEY (from_account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE notifications VALIDATE CONSTRAINT fk_5f8000766e; DROP TRIGGER IF EXISTS trigger_c252549a4eb1 ON notifications; DROP FUNCTION IF EXISTS trigger_c252549a4eb1(); ALTER TABLE \"notifications\" DROP COLUMN \"from_account_id\"; ALTER TABLE \"notifications\" RENAME COLUMN \"from_account_id_cm\" TO \"from_account_id\"; ALTER TABLE notifications RENAME CONSTRAINT fk_5f8000766e TO fk_fbd6b0bf9e; ALTER TABLE \"deprecated_preview_cards\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_37562b28d4f3()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_37562b28d4f3\nBEFORE INSERT OR UPDATE\nON \"deprecated_preview_cards\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_37562b28d4f3(); UPDATE \"deprecated_preview_cards\" SET \"id_cm\" = \"deprecated_preview_cards\".\"id\"; ALTER TABLE \"deprecated_preview_cards\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_deprecated_preview_cards_on_id_cm\" ON \"deprecated_preview_cards\" (\"id_cm\"); ALTER SEQUENCE deprecated_preview_cards_id_seq OWNED BY deprecated_preview_cards.id_cm; DROP TRIGGER IF EXISTS trigger_37562b28d4f3 ON deprecated_preview_cards; DROP FUNCTION IF EXISTS trigger_37562b28d4f3(); ALTER TABLE \"deprecated_preview_cards\" DROP COLUMN \"id\"; ALTER TABLE \"deprecated_preview_cards\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_deprecated_preview_cards_on_id_cm\" RENAME TO \"index_deprecated_preview_cards_on_id\"; ALTER TABLE \"deprecated_preview_cards\" ALTER COLUMN \"id\" SET DEFAULT nextval('deprecated_preview_cards_id_seq'::regclass); ALTER TABLE deprecated_preview_cards ADD PRIMARY KEY USING INDEX index_deprecated_preview_cards_on_id; ALTER TABLE \"account_domain_blocks\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_c4b524b4f25f()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_c4b524b4f25f\nBEFORE INSERT OR UPDATE\nON \"account_domain_blocks\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_c4b524b4f25f(); UPDATE \"account_domain_blocks\" SET \"id_cm\" = \"account_domain_blocks\".\"id\"; ALTER TABLE \"account_domain_blocks\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_account_domain_blocks_on_id_cm\" ON \"account_domain_blocks\" (\"id_cm\"); ALTER SEQUENCE account_domain_blocks_id_seq OWNED BY account_domain_blocks.id_cm; DROP TRIGGER IF EXISTS trigger_c4b524b4f25f ON account_domain_blocks; DROP FUNCTION IF EXISTS trigger_c4b524b4f25f(); ALTER TABLE \"account_domain_blocks\" DROP COLUMN \"id\"; ALTER TABLE \"account_domain_blocks\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_account_domain_blocks_on_id_cm\" RENAME TO \"index_account_domain_blocks_on_id\"; ALTER TABLE \"account_domain_blocks\" ALTER COLUMN \"id\" SET DEFAULT nextval('account_domain_blocks_id_seq'::regclass); ALTER TABLE account_domain_blocks ADD PRIMARY KEY USING INDEX index_account_domain_blocks_on_id; ALTER TABLE \"accounts\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_2dd7e2853678()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_2dd7e2853678\nBEFORE INSERT OR UPDATE\nON \"accounts\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_2dd7e2853678(); UPDATE \"accounts\" SET \"id_cm\" = \"accounts\".\"id\"; ALTER TABLE \"accounts\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_accounts_on_id_cm\" ON \"accounts\" (\"id_cm\"); ALTER TABLE statuses\nADD CONSTRAINT fk_0660b94871\nFOREIGN KEY (in_reply_to_account_id)\nREFERENCES accounts (id_cm)\nON DELETE SET NULL\nNOT VALID; ALTER TABLE statuses VALIDATE CONSTRAINT fk_0660b94871; ALTER TABLE \"statuses\" DROP CONSTRAINT \"fk_rails_5904f5f441\"; ALTER TABLE blocks\nADD CONSTRAINT fk_4b9c448eab\nFOREIGN KEY (target_account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE blocks VALIDATE CONSTRAINT fk_4b9c448eab; ALTER TABLE \"blocks\" DROP CONSTRAINT \"fk_rails_009e331529\"; ALTER TABLE follow_requests\nADD CONSTRAINT fk_80d088969d\nFOREIGN KEY (target_account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follow_requests VALIDATE CONSTRAINT fk_80d088969d; ALTER TABLE \"follow_requests\" DROP CONSTRAINT \"fk_rails_972b9f1173\"; ALTER TABLE follows\nADD CONSTRAINT fk_f6fa0d9562\nFOREIGN KEY (target_account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follows VALIDATE CONSTRAINT fk_f6fa0d9562; ALTER TABLE \"follows\" DROP CONSTRAINT \"fk_rails_ac4936d17b\"; ALTER TABLE mutes\nADD CONSTRAINT fk_63e1258328\nFOREIGN KEY (target_account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE mutes VALIDATE CONSTRAINT fk_63e1258328; ALTER TABLE \"mutes\" DROP CONSTRAINT \"fk_rails_802b245a68\"; ALTER TABLE reports\nADD CONSTRAINT fk_c9f8660f8e\nFOREIGN KEY (target_account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE reports VALIDATE CONSTRAINT fk_c9f8660f8e; ALTER TABLE \"reports\" DROP CONSTRAINT \"fk_rails_66528197fd\"; ALTER TABLE status_pins\nADD CONSTRAINT fk_486ee32ae6\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE status_pins VALIDATE CONSTRAINT fk_486ee32ae6; ALTER TABLE \"status_pins\" DROP CONSTRAINT \"fk_rails_c3470a9de3\"; ALTER TABLE subscriptions\nADD CONSTRAINT fk_6aba07389b\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE subscriptions VALIDATE CONSTRAINT fk_6aba07389b; ALTER TABLE \"subscriptions\" DROP CONSTRAINT \"fk_9847d1cbb5\"; ALTER TABLE users\nADD CONSTRAINT fk_edcd8555e4\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE users VALIDATE CONSTRAINT fk_edcd8555e4; ALTER TABLE \"users\" DROP CONSTRAINT \"fk_50500f500d\"; ALTER TABLE favourites\nADD CONSTRAINT fk_f7aa79965a\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE favourites VALIDATE CONSTRAINT fk_f7aa79965a; ALTER TABLE \"favourites\" DROP CONSTRAINT \"fk_5eb6c2b873\"; ALTER TABLE mutes\nADD CONSTRAINT fk_18e8831cee\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE mutes VALIDATE CONSTRAINT fk_18e8831cee; ALTER TABLE \"mutes\" DROP CONSTRAINT \"fk_b8d8daf315\"; ALTER TABLE follow_requests\nADD CONSTRAINT fk_64aed98d78\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follow_requests VALIDATE CONSTRAINT fk_64aed98d78; ALTER TABLE \"follow_requests\" DROP CONSTRAINT \"fk_76d644b0e7\"; ALTER TABLE notifications\nADD CONSTRAINT fk_55cd69b58f\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE notifications VALIDATE CONSTRAINT fk_55cd69b58f; ALTER TABLE \"notifications\" DROP CONSTRAINT \"fk_c141c8ee55\"; ALTER TABLE media_attachments\nADD CONSTRAINT fk_6738d919f1\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE SET NULL\nNOT VALID; ALTER TABLE media_attachments VALIDATE CONSTRAINT fk_6738d919f1; ALTER TABLE \"media_attachments\" DROP CONSTRAINT \"fk_96dd81e81b\"; ALTER TABLE mentions\nADD CONSTRAINT fk_c8d9aaf351\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE mentions VALIDATE CONSTRAINT fk_c8d9aaf351; ALTER TABLE \"mentions\" DROP CONSTRAINT \"fk_970d43f9d1\"; ALTER TABLE stream_entries\nADD CONSTRAINT fk_6335346276\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE stream_entries VALIDATE CONSTRAINT fk_6335346276; ALTER TABLE \"stream_entries\" DROP CONSTRAINT \"fk_5659b17554\"; ALTER TABLE imports\nADD CONSTRAINT fk_d9883b343c\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE imports VALIDATE CONSTRAINT fk_d9883b343c; ALTER TABLE \"imports\" DROP CONSTRAINT \"fk_6db1b6e408\"; ALTER TABLE conversation_mutes\nADD CONSTRAINT fk_d8b502dcd9\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE conversation_mutes VALIDATE CONSTRAINT fk_d8b502dcd9; ALTER TABLE \"conversation_mutes\" DROP CONSTRAINT \"fk_225b4212bb\"; ALTER TABLE blocks\nADD CONSTRAINT fk_a43cdf6ab0\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE blocks VALIDATE CONSTRAINT fk_a43cdf6ab0; ALTER TABLE \"blocks\" DROP CONSTRAINT \"fk_4269e03e65\"; ALTER TABLE statuses\nADD CONSTRAINT fk_a467fcf2ff\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE statuses VALIDATE CONSTRAINT fk_a467fcf2ff; ALTER TABLE \"statuses\" DROP CONSTRAINT \"fk_9bda1543f7\"; ALTER TABLE reports\nADD CONSTRAINT fk_873582c987\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE reports VALIDATE CONSTRAINT fk_873582c987; ALTER TABLE \"reports\" DROP CONSTRAINT \"fk_4b81f7522c\"; ALTER TABLE follows\nADD CONSTRAINT fk_23a3e6ed86\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follows VALIDATE CONSTRAINT fk_23a3e6ed86; ALTER TABLE \"follows\" DROP CONSTRAINT \"fk_32ed1b5560\"; ALTER TABLE account_domain_blocks\nADD CONSTRAINT fk_4517d4f714\nFOREIGN KEY (account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE account_domain_blocks VALIDATE CONSTRAINT fk_4517d4f714; ALTER TABLE \"account_domain_blocks\" DROP CONSTRAINT \"fk_206c6029bd\"; ALTER TABLE reports\nADD CONSTRAINT fk_43eab5e092\nFOREIGN KEY (action_taken_by_account_id)\nREFERENCES accounts (id_cm)\nON DELETE SET NULL\nNOT VALID; ALTER TABLE reports VALIDATE CONSTRAINT fk_43eab5e092; ALTER TABLE \"reports\" DROP CONSTRAINT \"fk_bca45b75fd\"; ALTER TABLE notifications\nADD CONSTRAINT fk_fda6d22177\nFOREIGN KEY (from_account_id)\nREFERENCES accounts (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE notifications VALIDATE CONSTRAINT fk_fda6d22177; ALTER TABLE \"notifications\" DROP CONSTRAINT \"fk_fbd6b0bf9e\"; ALTER SEQUENCE accounts_id_seq OWNED BY accounts.id_cm; DROP TRIGGER IF EXISTS trigger_2dd7e2853678 ON accounts; DROP FUNCTION IF EXISTS trigger_2dd7e2853678(); ALTER TABLE \"accounts\" DROP COLUMN \"id\"; ALTER TABLE \"accounts\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_accounts_on_id_cm\" RENAME TO \"index_accounts_on_id\"; ALTER TABLE \"accounts\" ALTER COLUMN \"id\" SET DEFAULT nextval('accounts_id_seq'::regclass); ALTER TABLE statuses RENAME CONSTRAINT fk_0660b94871 TO fk_c7fa917661; ALTER TABLE blocks RENAME CONSTRAINT fk_4b9c448eab TO fk_9571bfabc1; ALTER TABLE follow_requests RENAME CONSTRAINT fk_80d088969d TO fk_9291ec025d; ALTER TABLE follows RENAME CONSTRAINT fk_f6fa0d9562 TO fk_745ca29eac; ALTER TABLE mutes RENAME CONSTRAINT fk_63e1258328 TO fk_eecff219ea; ALTER TABLE reports RENAME CONSTRAINT fk_c9f8660f8e TO fk_eb37af34f0; ALTER TABLE status_pins RENAME CONSTRAINT fk_486ee32ae6 TO fk_d4cb435b62; ALTER TABLE subscriptions RENAME CONSTRAINT fk_6aba07389b TO fk_9847d1cbb5; ALTER TABLE users RENAME CONSTRAINT fk_edcd8555e4 TO fk_50500f500d; ALTER TABLE favourites RENAME CONSTRAINT fk_f7aa79965a TO fk_5eb6c2b873; ALTER TABLE mutes RENAME CONSTRAINT fk_18e8831cee TO fk_b8d8daf315; ALTER TABLE follow_requests RENAME CONSTRAINT fk_64aed98d78 TO fk_76d644b0e7; ALTER TABLE notifications RENAME CONSTRAINT fk_55cd69b58f TO fk_c141c8ee55; ALTER TABLE media_attachments RENAME CONSTRAINT fk_6738d919f1 TO fk_96dd81e81b; ALTER TABLE mentions RENAME CONSTRAINT fk_c8d9aaf351 TO fk_970d43f9d1; ALTER TABLE stream_entries RENAME CONSTRAINT fk_6335346276 TO fk_5659b17554; ALTER TABLE imports RENAME CONSTRAINT fk_d9883b343c TO fk_6db1b6e408; ALTER TABLE conversation_mutes RENAME CONSTRAINT fk_d8b502dcd9 TO fk_225b4212bb; ALTER TABLE blocks RENAME CONSTRAINT fk_a43cdf6ab0 TO fk_4269e03e65; ALTER TABLE statuses RENAME CONSTRAINT fk_a467fcf2ff TO fk_9bda1543f7; ALTER TABLE reports RENAME CONSTRAINT fk_873582c987 TO fk_4b81f7522c; ALTER TABLE follows RENAME CONSTRAINT fk_23a3e6ed86 TO fk_32ed1b5560; ALTER TABLE account_domain_blocks RENAME CONSTRAINT fk_4517d4f714 TO fk_206c6029bd; ALTER TABLE reports RENAME CONSTRAINT fk_43eab5e092 TO fk_bca45b75fd; ALTER TABLE notifications RENAME CONSTRAINT fk_fda6d22177 TO fk_fbd6b0bf9e; ALTER TABLE accounts ADD PRIMARY KEY USING INDEX index_accounts_on_id; ALTER TABLE \"blocks\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_0b6c10a1f258()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_0b6c10a1f258\nBEFORE INSERT OR UPDATE\nON \"blocks\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_0b6c10a1f258(); UPDATE \"blocks\" SET \"id_cm\" = \"blocks\".\"id\"; ALTER TABLE \"blocks\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_blocks_on_id_cm\" ON \"blocks\" (\"id_cm\"); ALTER SEQUENCE blocks_id_seq OWNED BY blocks.id_cm; DROP TRIGGER IF EXISTS trigger_0b6c10a1f258 ON blocks; DROP FUNCTION IF EXISTS trigger_0b6c10a1f258(); ALTER TABLE \"blocks\" DROP COLUMN \"id\"; ALTER TABLE \"blocks\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_blocks_on_id_cm\" RENAME TO \"index_blocks_on_id\"; ALTER TABLE \"blocks\" ALTER COLUMN \"id\" SET DEFAULT nextval('blocks_id_seq'::regclass); ALTER TABLE blocks ADD PRIMARY KEY USING INDEX index_blocks_on_id; ALTER TABLE \"conversation_mutes\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_21e35d1dffe5()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_21e35d1dffe5\nBEFORE INSERT OR UPDATE\nON \"conversation_mutes\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_21e35d1dffe5(); UPDATE \"conversation_mutes\" SET \"id_cm\" = \"conversation_mutes\".\"id\"; ALTER TABLE \"conversation_mutes\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_conversation_mutes_on_id_cm\" ON \"conversation_mutes\" (\"id_cm\"); ALTER SEQUENCE conversation_mutes_id_seq OWNED BY conversation_mutes.id_cm; DROP TRIGGER IF EXISTS trigger_21e35d1dffe5 ON conversation_mutes; DROP FUNCTION IF EXISTS trigger_21e35d1dffe5(); ALTER TABLE \"conversation_mutes\" DROP COLUMN \"id\"; ALTER TABLE \"conversation_mutes\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_conversation_mutes_on_id_cm\" RENAME TO \"index_conversation_mutes_on_id\"; ALTER TABLE \"conversation_mutes\" ALTER COLUMN \"id\" SET DEFAULT nextval('conversation_mutes_id_seq'::regclass); ALTER TABLE conversation_mutes ADD PRIMARY KEY USING INDEX index_conversation_mutes_on_id; ALTER TABLE \"domain_blocks\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_1c4802b95e09()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_1c4802b95e09\nBEFORE INSERT OR UPDATE\nON \"domain_blocks\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_1c4802b95e09(); UPDATE \"domain_blocks\" SET \"id_cm\" = \"domain_blocks\".\"id\"; ALTER TABLE \"domain_blocks\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_domain_blocks_on_id_cm\" ON \"domain_blocks\" (\"id_cm\"); ALTER SEQUENCE domain_blocks_id_seq OWNED BY domain_blocks.id_cm; DROP TRIGGER IF EXISTS trigger_1c4802b95e09 ON domain_blocks; DROP FUNCTION IF EXISTS trigger_1c4802b95e09(); ALTER TABLE \"domain_blocks\" DROP COLUMN \"id\"; ALTER TABLE \"domain_blocks\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_domain_blocks_on_id_cm\" RENAME TO \"index_domain_blocks_on_id\"; ALTER TABLE \"domain_blocks\" ALTER COLUMN \"id\" SET DEFAULT nextval('domain_blocks_id_seq'::regclass); ALTER TABLE domain_blocks ADD PRIMARY KEY USING INDEX index_domain_blocks_on_id; ALTER TABLE \"favourites\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_fce8be64a36d()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_fce8be64a36d\nBEFORE INSERT OR UPDATE\nON \"favourites\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_fce8be64a36d(); UPDATE \"favourites\" SET \"id_cm\" = \"favourites\".\"id\"; ALTER TABLE \"favourites\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_favourites_on_account_id_and_id_cm\" ON \"favourites\" USING btree (\"account_id\", \"id_cm\"); CREATE UNIQUE INDEX CONCURRENTLY \"index_favourites_on_id_cm\" ON \"favourites\" (\"id_cm\"); ALTER SEQUENCE favourites_id_seq OWNED BY favourites.id_cm; DROP TRIGGER IF EXISTS trigger_fce8be64a36d ON favourites; DROP FUNCTION IF EXISTS trigger_fce8be64a36d(); ALTER TABLE \"favourites\" DROP COLUMN \"id\"; ALTER TABLE \"favourites\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_favourites_on_account_id_and_id_cm\" RENAME TO \"index_favourites_on_account_id_and_id\"; ALTER INDEX \"index_favourites_on_id_cm\" RENAME TO \"index_favourites_on_id\"; ALTER TABLE \"favourites\" ALTER COLUMN \"id\" SET DEFAULT nextval('favourites_id_seq'::regclass); ALTER TABLE favourites ADD PRIMARY KEY USING INDEX index_favourites_on_id; ALTER TABLE \"follow_requests\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_3492960b6334()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_3492960b6334\nBEFORE INSERT OR UPDATE\nON \"follow_requests\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_3492960b6334(); UPDATE \"follow_requests\" SET \"id_cm\" = \"follow_requests\".\"id\"; ALTER TABLE \"follow_requests\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_follow_requests_on_id_cm\" ON \"follow_requests\" (\"id_cm\"); ALTER SEQUENCE follow_requests_id_seq OWNED BY follow_requests.id_cm; DROP TRIGGER IF EXISTS trigger_3492960b6334 ON follow_requests; DROP FUNCTION IF EXISTS trigger_3492960b6334(); ALTER TABLE \"follow_requests\" DROP COLUMN \"id\"; ALTER TABLE \"follow_requests\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_follow_requests_on_id_cm\" RENAME TO \"index_follow_requests_on_id\"; ALTER TABLE \"follow_requests\" ALTER COLUMN \"id\" SET DEFAULT nextval('follow_requests_id_seq'::regclass); ALTER TABLE follow_requests ADD PRIMARY KEY USING INDEX index_follow_requests_on_id; ALTER TABLE \"follows\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_00d3e6ac7cef()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_00d3e6ac7cef\nBEFORE INSERT OR UPDATE\nON \"follows\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_00d3e6ac7cef(); UPDATE \"follows\" SET \"id_cm\" = \"follows\".\"id\"; ALTER TABLE \"follows\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_follows_on_id_cm\" ON \"follows\" (\"id_cm\"); ALTER SEQUENCE follows_id_seq OWNED BY follows.id_cm; DROP TRIGGER IF EXISTS trigger_00d3e6ac7cef ON follows; DROP FUNCTION IF EXISTS trigger_00d3e6ac7cef(); ALTER TABLE \"follows\" DROP COLUMN \"id\"; ALTER TABLE \"follows\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_follows_on_id_cm\" RENAME TO \"index_follows_on_id\"; ALTER TABLE \"follows\" ALTER COLUMN \"id\" SET DEFAULT nextval('follows_id_seq'::regclass); ALTER TABLE follows ADD PRIMARY KEY USING INDEX index_follows_on_id; ALTER TABLE \"imports\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_1eac4b5041f6()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_1eac4b5041f6\nBEFORE INSERT OR UPDATE\nON \"imports\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_1eac4b5041f6(); UPDATE \"imports\" SET \"id_cm\" = \"imports\".\"id\"; ALTER TABLE \"imports\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_imports_on_id_cm\" ON \"imports\" (\"id_cm\"); ALTER SEQUENCE imports_id_seq OWNED BY imports.id_cm; DROP TRIGGER IF EXISTS trigger_1eac4b5041f6 ON imports; DROP FUNCTION IF EXISTS trigger_1eac4b5041f6(); ALTER TABLE \"imports\" DROP COLUMN \"id\"; ALTER TABLE \"imports\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_imports_on_id_cm\" RENAME TO \"index_imports_on_id\"; ALTER TABLE \"imports\" ALTER COLUMN \"id\" SET DEFAULT nextval('imports_id_seq'::regclass); ALTER TABLE imports ADD PRIMARY KEY USING INDEX index_imports_on_id; ALTER TABLE \"media_attachments\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_712092393b13()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_712092393b13\nBEFORE INSERT OR UPDATE\nON \"media_attachments\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_712092393b13(); UPDATE \"media_attachments\" SET \"id_cm\" = \"media_attachments\".\"id\"; ALTER TABLE \"media_attachments\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_media_attachments_on_id_cm\" ON \"media_attachments\" (\"id_cm\"); ALTER SEQUENCE media_attachments_id_seq OWNED BY media_attachments.id_cm; DROP TRIGGER IF EXISTS trigger_712092393b13 ON media_attachments; DROP FUNCTION IF EXISTS trigger_712092393b13(); ALTER TABLE \"media_attachments\" DROP COLUMN \"id\"; ALTER TABLE \"media_attachments\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_media_attachments_on_id_cm\" RENAME TO \"index_media_attachments_on_id\"; ALTER TABLE \"media_attachments\" ALTER COLUMN \"id\" SET DEFAULT nextval('media_attachments_id_seq'::regclass); ALTER TABLE media_attachments ADD PRIMARY KEY USING INDEX index_media_attachments_on_id; ALTER TABLE \"mentions\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_4d4618d9c95e()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_4d4618d9c95e\nBEFORE INSERT OR UPDATE\nON \"mentions\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_4d4618d9c95e(); UPDATE \"mentions\" SET \"id_cm\" = \"mentions\".\"id\"; ALTER TABLE \"mentions\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_mentions_on_id_cm\" ON \"mentions\" (\"id_cm\"); ALTER SEQUENCE mentions_id_seq OWNED BY mentions.id_cm; DROP TRIGGER IF EXISTS trigger_4d4618d9c95e ON mentions; DROP FUNCTION IF EXISTS trigger_4d4618d9c95e(); ALTER TABLE \"mentions\" DROP COLUMN \"id\"; ALTER TABLE \"mentions\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_mentions_on_id_cm\" RENAME TO \"index_mentions_on_id\"; ALTER TABLE \"mentions\" ALTER COLUMN \"id\" SET DEFAULT nextval('mentions_id_seq'::regclass); ALTER TABLE mentions ADD PRIMARY KEY USING INDEX index_mentions_on_id; ALTER TABLE \"mutes\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_180e788e9526()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_180e788e9526\nBEFORE INSERT OR UPDATE\nON \"mutes\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_180e788e9526(); UPDATE \"mutes\" SET \"id_cm\" = \"mutes\".\"id\"; ALTER TABLE \"mutes\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_mutes_on_id_cm\" ON \"mutes\" (\"id_cm\"); ALTER SEQUENCE mutes_id_seq OWNED BY mutes.id_cm; DROP TRIGGER IF EXISTS trigger_180e788e9526 ON mutes; DROP FUNCTION IF EXISTS trigger_180e788e9526(); ALTER TABLE \"mutes\" DROP COLUMN \"id\"; ALTER TABLE \"mutes\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_mutes_on_id_cm\" RENAME TO \"index_mutes_on_id\"; ALTER TABLE \"mutes\" ALTER COLUMN \"id\" SET DEFAULT nextval('mutes_id_seq'::regclass); ALTER TABLE mutes ADD PRIMARY KEY USING INDEX index_mutes_on_id; ALTER TABLE \"notifications\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_f4fef704201e()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_f4fef704201e\nBEFORE INSERT OR UPDATE\nON \"notifications\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_f4fef704201e(); UPDATE \"notifications\" SET \"id_cm\" = \"notifications\".\"id\"; ALTER TABLE \"notifications\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_notifications_on_id_and_account_id_and_activity_type_cm\" ON \"notifications\" USING btree (\"id_cm\" DESC, \"account_id\", \"activity_type\"); CREATE UNIQUE INDEX CONCURRENTLY \"index_notifications_on_id_cm\" ON \"notifications\" (\"id_cm\"); ALTER SEQUENCE notifications_id_seq OWNED BY notifications.id_cm; DROP TRIGGER IF EXISTS trigger_f4fef704201e ON notifications; DROP FUNCTION IF EXISTS trigger_f4fef704201e(); ALTER TABLE \"notifications\" DROP COLUMN \"id\"; ALTER TABLE \"notifications\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_notifications_on_id_cm\" RENAME TO \"index_notifications_on_id\"; ALTER TABLE \"notifications\" ALTER COLUMN \"id\" SET DEFAULT nextval('notifications_id_seq'::regclass); ALTER INDEX \"index_notifications_on_id_and_account_id_and_activity_type_cm\" RENAME TO \"index_notifications_on_id_and_account_id_and_activity_type\"; ALTER TABLE notifications ADD PRIMARY KEY USING INDEX index_notifications_on_id; ALTER TABLE \"oauth_access_grants\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_ace9401186cc()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_ace9401186cc\nBEFORE INSERT OR UPDATE\nON \"oauth_access_grants\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_ace9401186cc(); UPDATE \"oauth_access_grants\" SET \"id_cm\" = \"oauth_access_grants\".\"id\"; ALTER TABLE \"oauth_access_grants\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_oauth_access_grants_on_id_cm\" ON \"oauth_access_grants\" (\"id_cm\"); ALTER SEQUENCE oauth_access_grants_id_seq OWNED BY oauth_access_grants.id_cm; DROP TRIGGER IF EXISTS trigger_ace9401186cc ON oauth_access_grants; DROP FUNCTION IF EXISTS trigger_ace9401186cc(); ALTER TABLE \"oauth_access_grants\" DROP COLUMN \"id\"; ALTER TABLE \"oauth_access_grants\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_oauth_access_grants_on_id_cm\" RENAME TO \"index_oauth_access_grants_on_id\"; ALTER TABLE \"oauth_access_grants\" ALTER COLUMN \"id\" SET DEFAULT nextval('oauth_access_grants_id_seq'::regclass); ALTER TABLE oauth_access_grants ADD PRIMARY KEY USING INDEX index_oauth_access_grants_on_id; ALTER TABLE \"oauth_access_tokens\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_08efe31dff26()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_08efe31dff26\nBEFORE INSERT OR UPDATE\nON \"oauth_access_tokens\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_08efe31dff26(); UPDATE \"oauth_access_tokens\" SET \"id_cm\" = \"oauth_access_tokens\".\"id\"; ALTER TABLE \"oauth_access_tokens\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_oauth_access_tokens_on_id_cm\" ON \"oauth_access_tokens\" (\"id_cm\"); ALTER TABLE session_activations\nADD CONSTRAINT fk_3dac07a2b4\nFOREIGN KEY (access_token_id)\nREFERENCES oauth_access_tokens (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE session_activations VALIDATE CONSTRAINT fk_3dac07a2b4; ALTER TABLE \"session_activations\" DROP CONSTRAINT \"fk_957e5bda89\"; ALTER SEQUENCE oauth_access_tokens_id_seq OWNED BY oauth_access_tokens.id_cm; DROP TRIGGER IF EXISTS trigger_08efe31dff26 ON oauth_access_tokens; DROP FUNCTION IF EXISTS trigger_08efe31dff26(); ALTER TABLE \"oauth_access_tokens\" DROP COLUMN \"id\"; ALTER TABLE \"oauth_access_tokens\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_oauth_access_tokens_on_id_cm\" RENAME TO \"index_oauth_access_tokens_on_id\"; ALTER TABLE \"oauth_access_tokens\" ALTER COLUMN \"id\" SET DEFAULT nextval('oauth_access_tokens_id_seq'::regclass); ALTER TABLE session_activations RENAME CONSTRAINT fk_3dac07a2b4 TO fk_957e5bda89; ALTER TABLE oauth_access_tokens ADD PRIMARY KEY USING INDEX index_oauth_access_tokens_on_id; ALTER TABLE \"oauth_applications\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_258705f9958e()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_258705f9958e\nBEFORE INSERT OR UPDATE\nON \"oauth_applications\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_258705f9958e(); UPDATE \"oauth_applications\" SET \"id_cm\" = \"oauth_applications\".\"id\"; ALTER TABLE \"oauth_applications\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_oauth_applications_on_id_cm\" ON \"oauth_applications\" (\"id_cm\"); ALTER TABLE oauth_access_tokens\nADD CONSTRAINT fk_d9dae7a8b0\nFOREIGN KEY (application_id)\nREFERENCES oauth_applications (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_tokens VALIDATE CONSTRAINT fk_d9dae7a8b0; ALTER TABLE \"oauth_access_tokens\" DROP CONSTRAINT \"fk_f5fc4c1ee3\"; ALTER TABLE oauth_access_grants\nADD CONSTRAINT fk_692d557ba2\nFOREIGN KEY (application_id)\nREFERENCES oauth_applications (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_grants VALIDATE CONSTRAINT fk_692d557ba2; ALTER TABLE \"oauth_access_grants\" DROP CONSTRAINT \"fk_34d54b0a33\"; ALTER SEQUENCE oauth_applications_id_seq OWNED BY oauth_applications.id_cm; DROP TRIGGER IF EXISTS trigger_258705f9958e ON oauth_applications; DROP FUNCTION IF EXISTS trigger_258705f9958e(); ALTER TABLE \"oauth_applications\" DROP COLUMN \"id\"; ALTER TABLE \"oauth_applications\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_oauth_applications_on_id_cm\" RENAME TO \"index_oauth_applications_on_id\"; ALTER TABLE \"oauth_applications\" ALTER COLUMN \"id\" SET DEFAULT nextval('oauth_applications_id_seq'::regclass); ALTER TABLE oauth_access_tokens RENAME CONSTRAINT fk_d9dae7a8b0 TO fk_f5fc4c1ee3; ALTER TABLE oauth_access_grants RENAME CONSTRAINT fk_692d557ba2 TO fk_34d54b0a33; ALTER TABLE oauth_applications ADD PRIMARY KEY USING INDEX index_oauth_applications_on_id; ALTER TABLE \"reports\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_7d3eaa1688f6()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_7d3eaa1688f6\nBEFORE INSERT OR UPDATE\nON \"reports\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_7d3eaa1688f6(); UPDATE \"reports\" SET \"id_cm\" = \"reports\".\"id\"; ALTER TABLE \"reports\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_reports_on_id_cm\" ON \"reports\" (\"id_cm\"); ALTER SEQUENCE reports_id_seq OWNED BY reports.id_cm; DROP TRIGGER IF EXISTS trigger_7d3eaa1688f6 ON reports; DROP FUNCTION IF EXISTS trigger_7d3eaa1688f6(); ALTER TABLE \"reports\" DROP COLUMN \"id\"; ALTER TABLE \"reports\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_reports_on_id_cm\" RENAME TO \"index_reports_on_id\"; ALTER TABLE \"reports\" ALTER COLUMN \"id\" SET DEFAULT nextval('reports_id_seq'::regclass); ALTER TABLE reports ADD PRIMARY KEY USING INDEX index_reports_on_id; ALTER TABLE \"settings\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_d598df7124f8()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_d598df7124f8\nBEFORE INSERT OR UPDATE\nON \"settings\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_d598df7124f8(); UPDATE \"settings\" SET \"id_cm\" = \"settings\".\"id\"; ALTER TABLE \"settings\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_settings_on_id_cm\" ON \"settings\" (\"id_cm\"); ALTER SEQUENCE settings_id_seq OWNED BY settings.id_cm; DROP TRIGGER IF EXISTS trigger_d598df7124f8 ON settings; DROP FUNCTION IF EXISTS trigger_d598df7124f8(); ALTER TABLE \"settings\" DROP COLUMN \"id\"; ALTER TABLE \"settings\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_settings_on_id_cm\" RENAME TO \"index_settings_on_id\"; ALTER TABLE \"settings\" ALTER COLUMN \"id\" SET DEFAULT nextval('settings_id_seq'::regclass); ALTER TABLE settings ADD PRIMARY KEY USING INDEX index_settings_on_id; ALTER TABLE \"stream_entries\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_b22e28b6e1ee()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_b22e28b6e1ee\nBEFORE INSERT OR UPDATE\nON \"stream_entries\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_b22e28b6e1ee(); UPDATE \"stream_entries\" SET \"id_cm\" = \"stream_entries\".\"id\"; ALTER TABLE \"stream_entries\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_stream_entries_on_id_cm\" ON \"stream_entries\" (\"id_cm\"); ALTER SEQUENCE stream_entries_id_seq OWNED BY stream_entries.id_cm; DROP TRIGGER IF EXISTS trigger_b22e28b6e1ee ON stream_entries; DROP FUNCTION IF EXISTS trigger_b22e28b6e1ee(); ALTER TABLE \"stream_entries\" DROP COLUMN \"id\"; ALTER TABLE \"stream_entries\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_stream_entries_on_id_cm\" RENAME TO \"index_stream_entries_on_id\"; ALTER TABLE \"stream_entries\" ALTER COLUMN \"id\" SET DEFAULT nextval('stream_entries_id_seq'::regclass); ALTER TABLE stream_entries ADD PRIMARY KEY USING INDEX index_stream_entries_on_id; ALTER TABLE \"subscriptions\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_3694be9a3af4()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_3694be9a3af4\nBEFORE INSERT OR UPDATE\nON \"subscriptions\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_3694be9a3af4(); UPDATE \"subscriptions\" SET \"id_cm\" = \"subscriptions\".\"id\"; ALTER TABLE \"subscriptions\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_subscriptions_on_id_cm\" ON \"subscriptions\" (\"id_cm\"); ALTER SEQUENCE subscriptions_id_seq OWNED BY subscriptions.id_cm; DROP TRIGGER IF EXISTS trigger_3694be9a3af4 ON subscriptions; DROP FUNCTION IF EXISTS trigger_3694be9a3af4(); ALTER TABLE \"subscriptions\" DROP COLUMN \"id\"; ALTER TABLE \"subscriptions\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_subscriptions_on_id_cm\" RENAME TO \"index_subscriptions_on_id\"; ALTER TABLE \"subscriptions\" ALTER COLUMN \"id\" SET DEFAULT nextval('subscriptions_id_seq'::regclass); ALTER TABLE subscriptions ADD PRIMARY KEY USING INDEX index_subscriptions_on_id; ALTER TABLE \"tags\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_35cfda618141()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_35cfda618141\nBEFORE INSERT OR UPDATE\nON \"tags\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_35cfda618141(); UPDATE \"tags\" SET \"id_cm\" = \"tags\".\"id\"; ALTER TABLE \"tags\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_tags_on_id_cm\" ON \"tags\" (\"id_cm\"); ALTER TABLE statuses_tags\nADD CONSTRAINT fk_ad78828a84\nFOREIGN KEY (tag_id)\nREFERENCES tags (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE statuses_tags VALIDATE CONSTRAINT fk_ad78828a84; ALTER TABLE \"statuses_tags\" DROP CONSTRAINT \"fk_rails_623fc2c83d\"; ALTER SEQUENCE tags_id_seq OWNED BY tags.id_cm; DROP TRIGGER IF EXISTS trigger_35cfda618141 ON tags; DROP FUNCTION IF EXISTS trigger_35cfda618141(); ALTER TABLE \"tags\" DROP COLUMN \"id\"; ALTER TABLE \"tags\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_tags_on_id_cm\" RENAME TO \"index_tags_on_id\"; ALTER TABLE \"tags\" ALTER COLUMN \"id\" SET DEFAULT nextval('tags_id_seq'::regclass); ALTER TABLE statuses_tags RENAME CONSTRAINT fk_ad78828a84 TO fk_3081861e21; ALTER TABLE tags ADD PRIMARY KEY USING INDEX index_tags_on_id; ALTER TABLE \"users\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_d668994c38e3()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_d668994c38e3\nBEFORE INSERT OR UPDATE\nON \"users\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_d668994c38e3(); UPDATE \"users\" SET \"id_cm\" = \"users\".\"id\"; ALTER TABLE \"users\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_users_on_id_cm\" ON \"users\" (\"id_cm\"); ALTER TABLE oauth_applications\nADD CONSTRAINT fk_65a2cb2b47\nFOREIGN KEY (owner_id)\nREFERENCES users (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_applications VALIDATE CONSTRAINT fk_65a2cb2b47; ALTER TABLE \"oauth_applications\" DROP CONSTRAINT \"fk_rails_cc886e315a\"; ALTER TABLE web_settings\nADD CONSTRAINT fk_8d68387567\nFOREIGN KEY (user_id)\nREFERENCES users (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE web_settings VALIDATE CONSTRAINT fk_8d68387567; ALTER TABLE \"web_settings\" DROP CONSTRAINT \"fk_rails_550a4959e4\"; ALTER TABLE oauth_access_grants\nADD CONSTRAINT fk_de8cb6d9a8\nFOREIGN KEY (resource_owner_id)\nREFERENCES users (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_grants VALIDATE CONSTRAINT fk_de8cb6d9a8; ALTER TABLE \"oauth_access_grants\" DROP CONSTRAINT \"fk_rails_330c32d8d9\"; ALTER TABLE oauth_access_tokens\nADD CONSTRAINT fk_0cfe46062d\nFOREIGN KEY (resource_owner_id)\nREFERENCES users (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_tokens VALIDATE CONSTRAINT fk_0cfe46062d; ALTER TABLE \"oauth_access_tokens\" DROP CONSTRAINT \"fk_rails_ee63f25419\"; ALTER TABLE session_activations\nADD CONSTRAINT fk_26957cc840\nFOREIGN KEY (user_id)\nREFERENCES users (id_cm)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE session_activations VALIDATE CONSTRAINT fk_26957cc840; ALTER TABLE \"session_activations\" DROP CONSTRAINT \"fk_rails_dd343c7f5b\"; ALTER SEQUENCE users_id_seq OWNED BY users.id_cm; DROP TRIGGER IF EXISTS trigger_d668994c38e3 ON users; DROP FUNCTION IF EXISTS trigger_d668994c38e3(); ALTER TABLE \"users\" DROP COLUMN \"id\"; ALTER TABLE \"users\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_users_on_id_cm\" RENAME TO \"index_users_on_id\"; ALTER TABLE \"users\" ALTER COLUMN \"id\" SET DEFAULT nextval('users_id_seq'::regclass); ALTER TABLE oauth_applications RENAME CONSTRAINT fk_65a2cb2b47 TO fk_b0988c7c0a; ALTER TABLE web_settings RENAME CONSTRAINT fk_8d68387567 TO fk_11910667b2; ALTER TABLE oauth_access_grants RENAME CONSTRAINT fk_de8cb6d9a8 TO fk_63b044929b; ALTER TABLE oauth_access_tokens RENAME CONSTRAINT fk_0cfe46062d TO fk_e84df68546; ALTER TABLE session_activations RENAME CONSTRAINT fk_26957cc840 TO fk_e5fda67334; ALTER TABLE users ADD PRIMARY KEY USING INDEX index_users_on_id; ALTER TABLE \"web_settings\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_a486a8876b35()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_a486a8876b35\nBEFORE INSERT OR UPDATE\nON \"web_settings\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_a486a8876b35(); UPDATE \"web_settings\" SET \"id_cm\" = \"web_settings\".\"id\"; ALTER TABLE \"web_settings\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_web_settings_on_id_cm\" ON \"web_settings\" (\"id_cm\"); ALTER SEQUENCE web_settings_id_seq OWNED BY web_settings.id_cm; DROP TRIGGER IF EXISTS trigger_a486a8876b35 ON web_settings; DROP FUNCTION IF EXISTS trigger_a486a8876b35(); ALTER TABLE \"web_settings\" DROP COLUMN \"id\"; ALTER TABLE \"web_settings\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_web_settings_on_id_cm\" RENAME TO \"index_web_settings_on_id\"; ALTER TABLE \"web_settings\" ALTER COLUMN \"id\" SET DEFAULT nextval('web_settings_id_seq'::regclass); ALTER TABLE web_settings ADD PRIMARY KEY USING INDEX index_web_settings_on_id; ALTER TABLE \"statuses\" ADD \"in_reply_to_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_1a712ac3c981()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"in_reply_to_account_id_cm\" := NEW.\"in_reply_to_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_1a712ac3c981\nBEFORE INSERT OR UPDATE\nON \"statuses\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_1a712ac3c981(); UPDATE \"statuses\" SET \"in_reply_to_account_id_cm\" = \"statuses\".\"in_reply_to_account_id\"; ALTER TABLE statuses\nADD CONSTRAINT fk_24380e402d\nFOREIGN KEY (in_reply_to_account_id_cm)\nREFERENCES accounts (id)\nON DELETE SET NULL\nNOT VALID; ALTER TABLE statuses VALIDATE CONSTRAINT fk_24380e402d; DROP TRIGGER IF EXISTS trigger_1a712ac3c981 ON statuses; DROP FUNCTION IF EXISTS trigger_1a712ac3c981(); ALTER TABLE \"statuses\" DROP COLUMN \"in_reply_to_account_id\"; ALTER TABLE \"statuses\" RENAME COLUMN \"in_reply_to_account_id_cm\" TO \"in_reply_to_account_id\"; ALTER TABLE statuses RENAME CONSTRAINT fk_24380e402d TO fk_c7fa917661; ALTER TABLE \"oauth_applications\" ADD \"owner_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_3897f5936875()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"owner_id_cm\" := NEW.\"owner_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_3897f5936875\nBEFORE INSERT OR UPDATE\nON \"oauth_applications\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_3897f5936875(); UPDATE \"oauth_applications\" SET \"owner_id_cm\" = \"oauth_applications\".\"owner_id\"; CREATE INDEX CONCURRENTLY \"index_oauth_applications_on_owner_id_and_owner_type_cm\" ON \"oauth_applications\" USING btree (\"owner_id_cm\", \"owner_type\"); ALTER TABLE oauth_applications\nADD CONSTRAINT fk_f3d3313bbc\nFOREIGN KEY (owner_id_cm)\nREFERENCES users (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_applications VALIDATE CONSTRAINT fk_f3d3313bbc; DROP TRIGGER IF EXISTS trigger_3897f5936875 ON oauth_applications; DROP FUNCTION IF EXISTS trigger_3897f5936875(); ALTER TABLE \"oauth_applications\" DROP COLUMN \"owner_id\"; ALTER TABLE \"oauth_applications\" RENAME COLUMN \"owner_id_cm\" TO \"owner_id\"; ALTER INDEX \"index_oauth_applications_on_owner_id_and_owner_type_cm\" RENAME TO \"index_oauth_applications_on_owner_id_and_owner_type\"; ALTER TABLE oauth_applications RENAME CONSTRAINT fk_f3d3313bbc TO fk_b0988c7c0a; ALTER TABLE \"oauth_access_tokens\" ADD \"resource_owner_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_d4809aa7bdfb()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"resource_owner_id_cm\" := NEW.\"resource_owner_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_d4809aa7bdfb\nBEFORE INSERT OR UPDATE\nON \"oauth_access_tokens\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_d4809aa7bdfb(); UPDATE \"oauth_access_tokens\" SET \"resource_owner_id_cm\" = \"oauth_access_tokens\".\"resource_owner_id\"; CREATE INDEX CONCURRENTLY \"index_oauth_access_tokens_on_resource_owner_id_cm\" ON \"oauth_access_tokens\" USING btree (\"resource_owner_id_cm\"); ALTER TABLE oauth_access_tokens\nADD CONSTRAINT fk_6e4613030b\nFOREIGN KEY (resource_owner_id_cm)\nREFERENCES users (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_tokens VALIDATE CONSTRAINT fk_6e4613030b; DROP TRIGGER IF EXISTS trigger_d4809aa7bdfb ON oauth_access_tokens; DROP FUNCTION IF EXISTS trigger_d4809aa7bdfb(); ALTER TABLE \"oauth_access_tokens\" DROP COLUMN \"resource_owner_id\"; ALTER TABLE \"oauth_access_tokens\" RENAME COLUMN \"resource_owner_id_cm\" TO \"resource_owner_id\"; ALTER INDEX \"index_oauth_access_tokens_on_resource_owner_id_cm\" RENAME TO \"index_oauth_access_tokens_on_resource_owner_id\"; ALTER TABLE oauth_access_tokens RENAME CONSTRAINT fk_6e4613030b TO fk_e84df68546; ALTER TABLE \"oauth_access_grants\" ADD \"resource_owner_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_4ee32017d0c8()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"resource_owner_id_cm\" := NEW.\"resource_owner_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_4ee32017d0c8\nBEFORE INSERT OR UPDATE\nON \"oauth_access_grants\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_4ee32017d0c8(); UPDATE \"oauth_access_grants\" SET \"resource_owner_id_cm\" = \"oauth_access_grants\".\"resource_owner_id\"; ALTER TABLE \"oauth_access_grants\" ALTER COLUMN \"resource_owner_id_cm\" SET NOT NULL; ALTER TABLE oauth_access_grants\nADD CONSTRAINT fk_7dbdb99415\nFOREIGN KEY (resource_owner_id_cm)\nREFERENCES users (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE oauth_access_grants VALIDATE CONSTRAINT fk_7dbdb99415; DROP TRIGGER IF EXISTS trigger_4ee32017d0c8 ON oauth_access_grants; DROP FUNCTION IF EXISTS trigger_4ee32017d0c8(); ALTER TABLE \"oauth_access_grants\" DROP COLUMN \"resource_owner_id\"; ALTER TABLE \"oauth_access_grants\" RENAME COLUMN \"resource_owner_id_cm\" TO \"resource_owner_id\"; ALTER TABLE oauth_access_grants RENAME CONSTRAINT fk_7dbdb99415 TO fk_63b044929b; ALTER TABLE \"favourites\" ADD \"status_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_7fa34aadac52()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"status_id_cm\" := NEW.\"status_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_7fa34aadac52\nBEFORE INSERT OR UPDATE\nON \"favourites\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_7fa34aadac52(); UPDATE \"favourites\" SET \"status_id_cm\" = \"favourites\".\"status_id\"; ALTER TABLE \"favourites\" ALTER COLUMN \"status_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_favourites_on_account_id_and_status_id_cm\" ON \"favourites\" USING btree (\"account_id\", \"status_id_cm\"); CREATE INDEX CONCURRENTLY \"index_favourites_on_status_id_cm\" ON \"favourites\" USING btree (\"status_id_cm\"); ALTER TABLE favourites\nADD CONSTRAINT fk_a32d3a9b7e\nFOREIGN KEY (status_id_cm)\nREFERENCES statuses (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE favourites VALIDATE CONSTRAINT fk_a32d3a9b7e; DROP TRIGGER IF EXISTS trigger_7fa34aadac52 ON favourites; DROP FUNCTION IF EXISTS trigger_7fa34aadac52(); ALTER TABLE \"favourites\" DROP COLUMN \"status_id\"; ALTER TABLE \"favourites\" RENAME COLUMN \"status_id_cm\" TO \"status_id\"; ALTER INDEX \"index_favourites_on_account_id_and_status_id_cm\" RENAME TO \"index_favourites_on_account_id_and_status_id\"; ALTER INDEX \"index_favourites_on_status_id_cm\" RENAME TO \"index_favourites_on_status_id\"; ALTER TABLE favourites RENAME CONSTRAINT fk_a32d3a9b7e TO fk_b0e856845e; ALTER TABLE \"blocks\" ADD \"target_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_ade75febd671()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"target_account_id_cm\" := NEW.\"target_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_ade75febd671\nBEFORE INSERT OR UPDATE\nON \"blocks\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_ade75febd671(); UPDATE \"blocks\" SET \"target_account_id_cm\" = \"blocks\".\"target_account_id\"; ALTER TABLE \"blocks\" ALTER COLUMN \"target_account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_blocks_on_account_id_and_target_account_id_cm\" ON \"blocks\" USING btree (\"account_id\", \"target_account_id_cm\"); ALTER TABLE blocks\nADD CONSTRAINT fk_ea6530786c\nFOREIGN KEY (target_account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE blocks VALIDATE CONSTRAINT fk_ea6530786c; DROP TRIGGER IF EXISTS trigger_ade75febd671 ON blocks; DROP FUNCTION IF EXISTS trigger_ade75febd671(); ALTER TABLE \"blocks\" DROP COLUMN \"target_account_id\"; ALTER TABLE \"blocks\" RENAME COLUMN \"target_account_id_cm\" TO \"target_account_id\"; ALTER INDEX \"index_blocks_on_account_id_and_target_account_id_cm\" RENAME TO \"index_blocks_on_account_id_and_target_account_id\"; ALTER TABLE blocks RENAME CONSTRAINT fk_ea6530786c TO fk_9571bfabc1; ALTER TABLE \"mutes\" ADD \"target_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_0b941c992a25()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"target_account_id_cm\" := NEW.\"target_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_0b941c992a25\nBEFORE INSERT OR UPDATE\nON \"mutes\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_0b941c992a25(); UPDATE \"mutes\" SET \"target_account_id_cm\" = \"mutes\".\"target_account_id\"; ALTER TABLE \"mutes\" ALTER COLUMN \"target_account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_mutes_on_account_id_and_target_account_id_cm\" ON \"mutes\" USING btree (\"account_id\", \"target_account_id_cm\"); ALTER TABLE mutes\nADD CONSTRAINT fk_edae4e2c2c\nFOREIGN KEY (target_account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE mutes VALIDATE CONSTRAINT fk_edae4e2c2c; DROP TRIGGER IF EXISTS trigger_0b941c992a25 ON mutes; DROP FUNCTION IF EXISTS trigger_0b941c992a25(); ALTER TABLE \"mutes\" DROP COLUMN \"target_account_id\"; ALTER TABLE \"mutes\" RENAME COLUMN \"target_account_id_cm\" TO \"target_account_id\"; ALTER INDEX \"index_mutes_on_account_id_and_target_account_id_cm\" RENAME TO \"index_mutes_on_account_id_and_target_account_id\"; ALTER TABLE mutes RENAME CONSTRAINT fk_edae4e2c2c TO fk_eecff219ea; ALTER TABLE \"follows\" ADD \"target_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_f66e5f5063db()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"target_account_id_cm\" := NEW.\"target_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_f66e5f5063db\nBEFORE INSERT OR UPDATE\nON \"follows\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_f66e5f5063db(); UPDATE \"follows\" SET \"target_account_id_cm\" = \"follows\".\"target_account_id\"; ALTER TABLE \"follows\" ALTER COLUMN \"target_account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_follows_on_account_id_and_target_account_id_cm\" ON \"follows\" USING btree (\"account_id\", \"target_account_id_cm\"); ALTER TABLE follows\nADD CONSTRAINT fk_4933f0f9af\nFOREIGN KEY (target_account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follows VALIDATE CONSTRAINT fk_4933f0f9af; DROP TRIGGER IF EXISTS trigger_f66e5f5063db ON follows; DROP FUNCTION IF EXISTS trigger_f66e5f5063db(); ALTER TABLE \"follows\" DROP COLUMN \"target_account_id\"; ALTER TABLE \"follows\" RENAME COLUMN \"target_account_id_cm\" TO \"target_account_id\"; ALTER INDEX \"index_follows_on_account_id_and_target_account_id_cm\" RENAME TO \"index_follows_on_account_id_and_target_account_id\"; ALTER TABLE follows RENAME CONSTRAINT fk_4933f0f9af TO fk_745ca29eac; ALTER TABLE \"follow_requests\" ADD \"target_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_8e8ec0790f5a()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"target_account_id_cm\" := NEW.\"target_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_8e8ec0790f5a\nBEFORE INSERT OR UPDATE\nON \"follow_requests\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_8e8ec0790f5a(); UPDATE \"follow_requests\" SET \"target_account_id_cm\" = \"follow_requests\".\"target_account_id\"; ALTER TABLE \"follow_requests\" ALTER COLUMN \"target_account_id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_follow_requests_on_account_id_and_target_account_id_cm\" ON \"follow_requests\" USING btree (\"account_id\", \"target_account_id_cm\"); ALTER TABLE follow_requests\nADD CONSTRAINT fk_26cf6b0b01\nFOREIGN KEY (target_account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE follow_requests VALIDATE CONSTRAINT fk_26cf6b0b01; DROP TRIGGER IF EXISTS trigger_8e8ec0790f5a ON follow_requests; DROP FUNCTION IF EXISTS trigger_8e8ec0790f5a(); ALTER TABLE \"follow_requests\" DROP COLUMN \"target_account_id\"; ALTER TABLE \"follow_requests\" RENAME COLUMN \"target_account_id_cm\" TO \"target_account_id\"; ALTER INDEX \"index_follow_requests_on_account_id_and_target_account_id_cm\" RENAME TO \"index_follow_requests_on_account_id_and_target_account_id\"; ALTER TABLE follow_requests RENAME CONSTRAINT fk_26cf6b0b01 TO fk_9291ec025d; ALTER TABLE \"reports\" ADD \"target_account_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_6e2cdaf49965()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"target_account_id_cm\" := NEW.\"target_account_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_6e2cdaf49965\nBEFORE INSERT OR UPDATE\nON \"reports\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_6e2cdaf49965(); UPDATE \"reports\" SET \"target_account_id_cm\" = \"reports\".\"target_account_id\"; ALTER TABLE \"reports\" ALTER COLUMN \"target_account_id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_reports_on_target_account_id_cm\" ON \"reports\" USING btree (\"target_account_id_cm\"); ALTER TABLE reports\nADD CONSTRAINT fk_d1988ba02b\nFOREIGN KEY (target_account_id_cm)\nREFERENCES accounts (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE reports VALIDATE CONSTRAINT fk_d1988ba02b; DROP TRIGGER IF EXISTS trigger_6e2cdaf49965 ON reports; DROP FUNCTION IF EXISTS trigger_6e2cdaf49965(); ALTER TABLE \"reports\" DROP COLUMN \"target_account_id\"; ALTER TABLE \"reports\" RENAME COLUMN \"target_account_id_cm\" TO \"target_account_id\"; ALTER INDEX \"index_reports_on_target_account_id_cm\" RENAME TO \"index_reports_on_target_account_id\"; ALTER TABLE reports RENAME CONSTRAINT fk_d1988ba02b TO fk_eb37af34f0; ALTER TABLE \"settings\" ADD \"thing_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_5f7cec9d8962()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"thing_id_cm\" := NEW.\"thing_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_5f7cec9d8962\nBEFORE INSERT OR UPDATE\nON \"settings\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_5f7cec9d8962(); UPDATE \"settings\" SET \"thing_id_cm\" = \"settings\".\"thing_id\"; CREATE UNIQUE INDEX CONCURRENTLY \"index_settings_on_thing_type_and_thing_id_and_var_cm\" ON \"settings\" USING btree (\"thing_type\", \"thing_id_cm\", \"var\"); DROP TRIGGER IF EXISTS trigger_5f7cec9d8962 ON settings; DROP FUNCTION IF EXISTS trigger_5f7cec9d8962(); ALTER TABLE \"settings\" DROP COLUMN \"thing_id\"; ALTER TABLE \"settings\" RENAME COLUMN \"thing_id_cm\" TO \"thing_id\"; ALTER INDEX \"index_settings_on_thing_type_and_thing_id_and_var_cm\" RENAME TO \"index_settings_on_thing_type_and_thing_id_and_var\"; ALTER TABLE \"web_settings\" ADD \"user_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_98b814f4ab17()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"user_id_cm\" := NEW.\"user_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_98b814f4ab17\nBEFORE INSERT OR UPDATE\nON \"web_settings\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_98b814f4ab17(); UPDATE \"web_settings\" SET \"user_id_cm\" = \"web_settings\".\"user_id\"; CREATE UNIQUE INDEX CONCURRENTLY \"index_web_settings_on_user_id_cm\" ON \"web_settings\" USING btree (\"user_id_cm\"); ALTER TABLE web_settings\nADD CONSTRAINT fk_cefe267d11\nFOREIGN KEY (user_id_cm)\nREFERENCES users (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE web_settings VALIDATE CONSTRAINT fk_cefe267d11; DROP TRIGGER IF EXISTS trigger_98b814f4ab17 ON web_settings; DROP FUNCTION IF EXISTS trigger_98b814f4ab17(); ALTER TABLE \"web_settings\" DROP COLUMN \"user_id\"; ALTER TABLE \"web_settings\" RENAME COLUMN \"user_id_cm\" TO \"user_id\"; ALTER INDEX \"index_web_settings_on_user_id_cm\" RENAME TO \"index_web_settings_on_user_id\"; ALTER TABLE web_settings RENAME CONSTRAINT fk_cefe267d11 TO fk_11910667b2; ALTER TABLE \"session_activations\" ADD \"user_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_22de3fd7cb4d()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"user_id_cm\" := NEW.\"user_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_22de3fd7cb4d\nBEFORE INSERT OR UPDATE\nON \"session_activations\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_22de3fd7cb4d(); UPDATE \"session_activations\" SET \"user_id_cm\" = \"session_activations\".\"user_id\"; ALTER TABLE \"session_activations\" ALTER COLUMN \"user_id_cm\" SET NOT NULL; CREATE INDEX CONCURRENTLY \"index_session_activations_on_user_id_cm\" ON \"session_activations\" USING btree (\"user_id_cm\"); ALTER TABLE session_activations\nADD CONSTRAINT fk_674bf25a8c\nFOREIGN KEY (user_id_cm)\nREFERENCES users (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE session_activations VALIDATE CONSTRAINT fk_674bf25a8c; DROP TRIGGER IF EXISTS trigger_22de3fd7cb4d ON session_activations; DROP FUNCTION IF EXISTS trigger_22de3fd7cb4d(); ALTER TABLE \"session_activations\" DROP COLUMN \"user_id\"; ALTER TABLE \"session_activations\" RENAME COLUMN \"user_id_cm\" TO \"user_id\"; ALTER INDEX \"index_session_activations_on_user_id_cm\" RENAME TO \"index_session_activations_on_user_id\"; ALTER TABLE session_activations RENAME CONSTRAINT fk_674bf25a8c TO fk_e5fda67334; ALTER TABLE \"session_activations\" ADD \"web_push_subscription_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_916841c9d254()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"web_push_subscription_id_cm\" := NEW.\"web_push_subscription_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_916841c9d254\nBEFORE INSERT OR UPDATE\nON \"session_activations\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_916841c9d254(); UPDATE \"session_activations\" SET \"web_push_subscription_id_cm\" = \"session_activations\".\"web_push_subscription_id\"; DROP TRIGGER IF EXISTS trigger_916841c9d254 ON session_activations; DROP FUNCTION IF EXISTS trigger_916841c9d254(); ALTER TABLE \"session_activations\" DROP COLUMN \"web_push_subscription_id\"; ALTER TABLE \"session_activations\" RENAME COLUMN \"web_push_subscription_id_cm\" TO \"web_push_subscription_id\"",
    },
    Migration {
        version: 20170920024819,
        sql: "ALTER TABLE statuses ALTER COLUMN id SET DEFAULT timestamp_id('statuses')",
    },
    Migration {
        version: 20170920032311,
        sql: "",
    },
    Migration {
        version: 20170924022025,
        sql: "ALTER TABLE \"statuses_tags\" ALTER COLUMN \"tag_id\" TYPE bigint",
    },
    Migration {
        version: 20170927215609,
        sql: "ALTER TABLE \"media_attachments\" ADD \"description\" text",
    },
    Migration {
        version: 20170928082043,
        sql: "CREATE TABLE \"email_domain_blocks\" (\"id\" bigserial primary key, \"domain\" character varying NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20171005102658,
        sql: "CREATE TABLE \"account_moderation_notes\" (\"id\" bigserial primary key, \"content\" text NOT NULL, \"account_id\" bigint, \"target_account_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_account_moderation_notes_on_account_id\" ON \"account_moderation_notes\" (\"account_id\"); CREATE INDEX \"index_account_moderation_notes_on_target_account_id\" ON \"account_moderation_notes\" (\"target_account_id\"); ALTER TABLE \"account_moderation_notes\" ADD CONSTRAINT \"fk_rails_dd62ed5ac3\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")",
    },
    Migration {
        version: 20171005171936,
        sql: "ALTER TABLE \"custom_emojis\" ADD \"disabled\" bool DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20171006142024,
        sql: "ALTER TABLE \"custom_emojis\" ADD \"uri\" character varying, ADD \"image_remote_url\" character varying",
    },
    Migration {
        version: 20171010023049,
        sql: "ALTER TABLE \"account_moderation_notes\" ADD CONSTRAINT \"fk_rails_3f8b75089b\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")",
    },
    Migration {
        version: 20171010025614,
        sql: "ALTER TABLE \"account_moderation_notes\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"account_moderation_notes\" ALTER COLUMN \"target_account_id\" SET NOT NULL",
    },
    Migration {
        version: 20171020084748,
        sql: "ALTER TABLE \"custom_emojis\" ADD \"visible_in_picker\" boolean DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20171028221157,
        sql: "ALTER TABLE \"follows\" ADD \"show_reblogs\" boolean DEFAULT TRUE NOT NULL; ALTER TABLE \"follow_requests\" ADD \"show_reblogs\" boolean DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20171107143332,
        sql: "ALTER TABLE \"accounts\" ADD \"memorial\" bool DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20171107143624,
        sql: "ALTER TABLE \"users\" ADD \"disabled\" bool DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20171109012327,
        sql: "ALTER TABLE \"users\" ADD \"moderator\" bool DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20171114080328,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_email_domain_blocks_on_domain\" ON \"email_domain_blocks\" (\"domain\"); ALTER TABLE \"email_domain_blocks\" ALTER COLUMN \"domain\" SET DEFAULT ''",
    },
    Migration {
        version: 20171114231651,
        sql: "CREATE TABLE \"lists\" (\"id\" bigserial primary key, \"account_id\" bigint, \"title\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_3853b78dac\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_lists_on_account_id\" ON \"lists\" (\"account_id\")",
    },
    Migration {
        version: 20171116161857,
        sql: "CREATE TABLE \"list_accounts\" (\"id\" bigserial primary key, \"list_id\" bigint NOT NULL, \"account_id\" bigint NOT NULL, \"follow_id\" bigint NOT NULL, CONSTRAINT \"fk_rails_e54e356c88\"\nFOREIGN KEY (\"list_id\")\n  REFERENCES \"lists\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_85fee9d6ab\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_40f9cc29f1\"\nFOREIGN KEY (\"follow_id\")\n  REFERENCES \"follows\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_list_accounts_on_list_id\" ON \"list_accounts\" (\"list_id\"); CREATE INDEX \"index_list_accounts_on_account_id\" ON \"list_accounts\" (\"account_id\"); CREATE INDEX \"index_list_accounts_on_follow_id\" ON \"list_accounts\" (\"follow_id\"); CREATE UNIQUE INDEX \"index_list_accounts_on_account_id_and_list_id\" ON \"list_accounts\" (\"account_id\", \"list_id\"); CREATE INDEX \"index_list_accounts_on_list_id_and_account_id\" ON \"list_accounts\" (\"list_id\", \"account_id\")",
    },
    Migration {
        version: 20171118012443,
        sql: "ALTER TABLE \"accounts\" ADD \"moved_to_account_id\" bigint DEFAULT NULL; ALTER TABLE \"accounts\" ADD CONSTRAINT \"fk_rails_2320833084\"\nFOREIGN KEY (\"moved_to_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL",
    },
    Migration {
        version: 20171119172437,
        sql: "CREATE TABLE \"admin_action_logs\" (\"id\" bigserial primary key, \"account_id\" bigint, \"action\" character varying DEFAULT '' NOT NULL, \"target_type\" character varying, \"target_id\" bigint, \"recorded_changes\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_a7667297fa\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_admin_action_logs_on_account_id\" ON \"admin_action_logs\" (\"account_id\"); CREATE INDEX \"index_admin_action_logs_on_target_type_and_target_id\" ON \"admin_action_logs\" (\"target_type\", \"target_id\")",
    },
    Migration {
        version: 20171122120436,
        sql: "",
    },
    Migration {
        version: 20171125024930,
        sql: "CREATE TABLE \"invites\" (\"id\" bigserial primary key, \"user_id\" bigint, \"code\" character varying DEFAULT '' NOT NULL, \"expires_at\" timestamp DEFAULT NULL, \"max_uses\" integer DEFAULT NULL, \"uses\" integer DEFAULT 0 NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_ff69dbb2ac\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_invites_on_user_id\" ON \"invites\" (\"user_id\"); CREATE UNIQUE INDEX \"index_invites_on_code\" ON \"invites\" (\"code\")",
    },
    Migration {
        version: 20171125031751,
        sql: "ALTER TABLE \"users\" ADD \"invite_id\" bigint DEFAULT NULL; ALTER TABLE \"users\" ADD CONSTRAINT \"fk_rails_8fb2a43e88\"\nFOREIGN KEY (\"invite_id\")\n  REFERENCES \"invites\" (\"id\")\n ON DELETE SET NULL",
    },
    Migration {
        version: 20171125185353,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_reblog_of_id_and_account_id\" ON \"statuses\" (\"reblog_of_id\", \"account_id\")",
    },
    Migration {
        version: 20171125190735,
        sql: "DROP INDEX IF EXISTS index_statuses_on_account_id_and_reblog_of_id; DROP INDEX  IF EXISTS \"index_statuses_on_reblog_of_id\"",
    },
    Migration {
        version: 20171129172043,
        sql: "CREATE INDEX CONCURRENTLY \"index_stream_entries_on_account_id_and_activity_type_and_id\" ON \"stream_entries\" (\"account_id\", \"activity_type\", \"id\"); DROP INDEX  \"index_stream_entries_on_account_id\"",
    },
    Migration {
        version: 20171130000000,
        sql: "ALTER TABLE \"preview_cards\" ADD \"embed_url\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20171201000000,
        sql: "ALTER TABLE \"lists\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20171212195226,
        sql: "DROP INDEX  \"index_list_accounts_on_account_id\"; DROP INDEX  \"index_list_accounts_on_list_id\"",
    },
    Migration {
        version: 20171226094803,
        sql: "CREATE INDEX CONCURRENTLY \"index_notifications_on_account_id_and_id\" ON \"notifications\" (\"account_id\", \"id\" DESC); DROP INDEX  \"index_notifications_on_id_and_account_id_and_activity_type\"",
    },
    Migration {
        version: 20180106000232,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_20180106\" ON \"statuses\" (\"account_id\", \"id\" DESC, \"visibility\", \"updated_at\"); DROP INDEX  \"index_statuses_on_account_id_id\"",
    },
    Migration {
        version: 20180109143959,
        sql: "ALTER TABLE \"users\" ADD \"remember_token\" character varying",
    },
    Migration {
        version: 20180204034416,
        sql: "CREATE TABLE \"identities\" (\"id\" serial NOT NULL PRIMARY KEY, \"user_id\" integer, \"provider\" character varying DEFAULT '' NOT NULL, \"uid\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_5373344100\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_identities_on_user_id\" ON \"identities\" (\"user_id\")",
    },
    Migration {
        version: 20180206000000,
        sql: "ALTER TABLE \"invites\" ALTER COLUMN \"user_id\" SET NOT NULL; ALTER TABLE \"web_settings\" ALTER COLUMN \"user_id\" SET NOT NULL",
    },
    Migration {
        version: 20180211015820,
        sql: "CREATE TABLE \"backups\" (\"id\" bigserial primary key, \"user_id\" bigint, \"dump_file_name\" character varying, \"dump_content_type\" character varying, \"dump_file_size\" bigint, \"dump_updated_at\" timestamp, \"processed\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_096669d221\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE SET NULL); CREATE INDEX \"index_backups_on_user_id\" ON \"backups\" (\"user_id\")",
    },
    Migration {
        version: 20180304013859,
        sql: "ALTER TABLE \"accounts\" ADD \"featured_collection_url\" character varying",
    },
    Migration {
        version: 20180310000000,
        sql: "ALTER TABLE \"notifications\" ALTER COLUMN \"activity_id\" SET NOT NULL; ALTER TABLE \"notifications\" ALTER COLUMN \"activity_type\" SET NOT NULL; ALTER TABLE \"notifications\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"notifications\" ALTER COLUMN \"from_account_id\" SET NOT NULL",
    },
    Migration {
        version: 20180402031200,
        sql: "ALTER TABLE \"reports\" ADD \"assigned_account_id\" bigint DEFAULT NULL; ALTER TABLE \"reports\" ADD CONSTRAINT \"fk_rails_4e7a498fb4\"\nFOREIGN KEY (\"assigned_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL",
    },
    Migration {
        version: 20180402040909,
        sql: "CREATE TABLE \"report_notes\" (\"id\" bigserial primary key, \"content\" text NOT NULL, \"report_id\" bigint NOT NULL, \"account_id\" bigint NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_report_notes_on_report_id\" ON \"report_notes\" (\"report_id\"); CREATE INDEX \"index_report_notes_on_account_id\" ON \"report_notes\" (\"account_id\"); ALTER TABLE \"report_notes\" ADD CONSTRAINT \"fk_rails_7fa83a61eb\"\nFOREIGN KEY (\"report_id\")\n  REFERENCES \"reports\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"report_notes\" ADD CONSTRAINT \"fk_rails_cae66353f3\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20180410204633,
        sql: "ALTER TABLE \"accounts\" ADD \"fields\" jsonb",
    },
    Migration {
        version: 20180416210259,
        sql: "ALTER TABLE \"follows\" ADD \"uri\" character varying; ALTER TABLE \"follow_requests\" ADD \"uri\" character varying; ALTER TABLE \"blocks\" ADD \"uri\" character varying",
    },
    Migration {
        version: 20180506221944,
        sql: "ALTER TABLE \"accounts\" ADD \"actor_type\" character varying",
    },
    Migration {
        version: 20180510214435,
        sql: "ALTER TABLE \"web_push_subscriptions\" ADD \"access_token_id\" bigint DEFAULT NULL; ALTER TABLE \"web_push_subscriptions\" ADD CONSTRAINT \"fk_rails_751a9f390b\"\nFOREIGN KEY (\"access_token_id\")\n  REFERENCES \"oauth_access_tokens\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"web_push_subscriptions\" ADD \"user_id\" bigint DEFAULT NULL; ALTER TABLE \"web_push_subscriptions\" ADD CONSTRAINT \"fk_rails_b006f28dac\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20180510230049,
        sql: "CREATE INDEX CONCURRENTLY \"index_web_push_subscriptions_on_user_id\" ON \"web_push_subscriptions\" (\"user_id\"); CREATE INDEX CONCURRENTLY \"index_web_push_subscriptions_on_access_token_id\" ON \"web_push_subscriptions\" (\"access_token_id\")",
    },
    Migration {
        version: 20180514130000,
        sql: "",
    },
    Migration {
        version: 20180514140000,
        sql: "CREATE INDEX CONCURRENTLY IF NOT EXISTS index_statuses_20180106 ON statuses USING btree (account_id, id DESC, visibility, updated_at); DROP INDEX CONCURRENTLY IF EXISTS index_statuses_on_account_id_and_id_and_visibility; DROP INDEX CONCURRENTLY IF EXISTS index_statuses_on_account_id_and_id",
    },
    Migration {
        version: 20180528141303,
        sql: "CREATE TEMP TABLE mastodon_duplicate_account_map AS SELECT id AS duplicate_id, reference_id, domain IS NULL AS local, public_key IS NOT DISTINCT FROM reference_public_key AS same_key FROM (SELECT id, domain, public_key, first_value(id) OVER duplicate_accounts AS reference_id, first_value(public_key) OVER duplicate_accounts AS reference_public_key, row_number() OVER duplicate_accounts AS position FROM accounts WINDOW duplicate_accounts AS (PARTITION BY lower(username), lower(domain) ORDER BY CASE WHEN domain IS NULL THEN extract(epoch FROM created_at) ELSE -extract(epoch FROM updated_at) END, id)) accounts_with_reference WHERE position > 1; UPDATE statuses SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE statuses.account_id = map.duplicate_id AND map.same_key; UPDATE mentions SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE mentions.account_id = map.duplicate_id AND map.same_key; UPDATE status_pins SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE status_pins.account_id = map.duplicate_id AND map.same_key; UPDATE stream_entries SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE stream_entries.account_id = map.duplicate_id AND map.same_key; DELETE FROM favourites duplicate USING mastodon_duplicate_account_map map WHERE duplicate.account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM favourites existing WHERE existing.account_id = map.reference_id AND existing.status_id = duplicate.status_id); UPDATE favourites SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE favourites.account_id = map.duplicate_id AND map.same_key; DELETE FROM follows duplicate USING mastodon_duplicate_account_map map WHERE duplicate.account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM follows existing WHERE existing.account_id = map.reference_id AND existing.target_account_id = duplicate.target_account_id); UPDATE follows SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE follows.account_id = map.duplicate_id AND map.same_key; DELETE FROM follow_requests duplicate USING mastodon_duplicate_account_map map WHERE duplicate.account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM follow_requests existing WHERE existing.account_id = map.reference_id AND existing.target_account_id = duplicate.target_account_id); UPDATE follow_requests SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE follow_requests.account_id = map.duplicate_id AND map.same_key; DELETE FROM blocks duplicate USING mastodon_duplicate_account_map map WHERE duplicate.account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM blocks existing WHERE existing.account_id = map.reference_id AND existing.target_account_id = duplicate.target_account_id); UPDATE blocks SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE blocks.account_id = map.duplicate_id AND map.same_key; DELETE FROM mutes duplicate USING mastodon_duplicate_account_map map WHERE duplicate.account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM mutes existing WHERE existing.account_id = map.reference_id AND existing.target_account_id = duplicate.target_account_id); UPDATE mutes SET account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE mutes.account_id = map.duplicate_id AND map.same_key; DELETE FROM follows duplicate USING mastodon_duplicate_account_map map WHERE duplicate.target_account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM follows existing WHERE existing.target_account_id = map.reference_id AND existing.account_id = duplicate.account_id); UPDATE follows SET target_account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE follows.target_account_id = map.duplicate_id AND map.same_key; DELETE FROM follow_requests duplicate USING mastodon_duplicate_account_map map WHERE duplicate.target_account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM follow_requests existing WHERE existing.target_account_id = map.reference_id AND existing.account_id = duplicate.account_id); UPDATE follow_requests SET target_account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE follow_requests.target_account_id = map.duplicate_id AND map.same_key; DELETE FROM blocks duplicate USING mastodon_duplicate_account_map map WHERE duplicate.target_account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM blocks existing WHERE existing.target_account_id = map.reference_id AND existing.account_id = duplicate.account_id); UPDATE blocks SET target_account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE blocks.target_account_id = map.duplicate_id AND map.same_key; DELETE FROM mutes duplicate USING mastodon_duplicate_account_map map WHERE duplicate.target_account_id = map.duplicate_id AND map.same_key AND EXISTS (SELECT 1 FROM mutes existing WHERE existing.target_account_id = map.reference_id AND existing.account_id = duplicate.account_id); UPDATE mutes SET target_account_id = map.reference_id FROM mastodon_duplicate_account_map map WHERE mutes.target_account_id = map.duplicate_id AND map.same_key; DELETE FROM users USING mastodon_duplicate_account_map map WHERE users.account_id = map.duplicate_id AND map.local; DELETE FROM accounts USING mastodon_duplicate_account_map map WHERE accounts.id = map.duplicate_id; DROP INDEX  IF EXISTS \"index_accounts_on_username_and_domain_lower\"; CREATE UNIQUE INDEX CONCURRENTLY index_accounts_on_username_and_domain_lower ON accounts (lower(username), lower(domain)); DROP INDEX  IF EXISTS \"index_accounts_on_username_and_domain\"; DROP TABLE mastodon_duplicate_account_map",
    },
    Migration {
        version: 20180608213548,
        sql: "DELETE FROM follows f USING blocks b WHERE f.account_id = b.target_account_id AND f.target_account_id = b.account_id; DELETE FROM follows f USING accounts a, account_domain_blocks b WHERE lower(b.domain) = lower(a.domain) AND f.account_id = a.id AND f.target_account_id = b.account_id",
    },
    Migration {
        version: 20180609104432,
        sql: "DELETE FROM web_push_subscriptions w WHERE w.user_id IS NULL AND NOT EXISTS (SELECT 1 FROM session_activations s WHERE s.web_push_subscription_id = w.id); UPDATE web_push_subscriptions w SET user_id = s.user_id FROM session_activations s WHERE w.user_id IS NULL AND s.web_push_subscription_id = w.id",
    },
    Migration {
        version: 20180615122121,
        sql: "ALTER TABLE \"invites\" ADD \"autofollow\" bool DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20180616192031,
        sql: "ALTER TABLE \"users\" ADD \"chosen_languages\" character varying[] DEFAULT NULL",
    },
    Migration {
        version: 20180617162849,
        sql: "DROP INDEX  \"index_statuses_on_conversation_id\"; DROP INDEX  \"index_users_on_filtered_languages\"; DROP INDEX  \"index_backups_on_user_id\"",
    },
    Migration {
        version: 20180628181026,
        sql: "CREATE TABLE \"custom_filters\" (\"id\" bigserial primary key, \"account_id\" bigint, \"expires_at\" timestamp, \"phrase\" text DEFAULT '' NOT NULL, \"context\" character varying[] DEFAULT '{}' NOT NULL, \"irreversible\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_8b8d786993\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_custom_filters_on_account_id\" ON \"custom_filters\" (\"account_id\")",
    },
    Migration {
        version: 20180707154237,
        sql: "ALTER TABLE \"custom_filters\" ADD \"whole_word\" boolean DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20180711152640,
        sql: "CREATE TABLE \"relays\" (\"id\" bigserial primary key, \"inbox_url\" character varying DEFAULT '' NOT NULL, \"enabled\" boolean DEFAULT FALSE NOT NULL, \"follow_activity_id\" character varying, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_relays_on_enabled\" ON \"relays\" (\"enabled\")",
    },
    Migration {
        version: 20180808175627,
        sql: "CREATE TABLE \"account_pins\" (\"id\" bigserial primary key, \"account_id\" bigint, \"target_account_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_d44979e5dd\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a176e26c37\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_pins_on_account_id\" ON \"account_pins\" (\"account_id\"); CREATE INDEX \"index_account_pins_on_target_account_id\" ON \"account_pins\" (\"target_account_id\"); CREATE UNIQUE INDEX \"index_account_pins_on_account_id_and_target_account_id\" ON \"account_pins\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20180812123222,
        sql: "ALTER TABLE \"relays\" ADD \"state\" integer DEFAULT 0 NOT NULL; UPDATE relays SET state = 2 WHERE enabled = true; ALTER TABLE \"relays\" DROP COLUMN \"enabled\"",
    },
    Migration {
        version: 20180812162710,
        sql: "CREATE TABLE \"status_stats\" (\"id\" bigserial primary key, \"status_id\" bigint NOT NULL, \"replies_count\" bigint DEFAULT 0 NOT NULL, \"reblogs_count\" bigint DEFAULT 0 NOT NULL, \"favourites_count\" bigint DEFAULT 0 NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_4a247aac42\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_status_stats_on_status_id\" ON \"status_stats\" (\"status_id\")",
    },
    Migration {
        version: 20180812173710,
        sql: "INSERT INTO status_stats (status_id, reblogs_count, favourites_count, created_at, updated_at) SELECT id, reblogs_count, favourites_count, created_at, updated_at FROM statuses ON CONFLICT (status_id) DO UPDATE SET reblogs_count = EXCLUDED.reblogs_count, favourites_count = EXCLUDED.favourites_count",
    },
    Migration {
        version: 20180814171349,
        sql: "ALTER TABLE \"oauth_applications\" ADD \"confidential\" boolean DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20180820232245,
        sql: "CREATE INDEX CONCURRENTLY \"index_follows_on_target_account_id\" ON \"follows\" (\"target_account_id\"); CREATE INDEX CONCURRENTLY \"index_blocks_on_target_account_id\" ON \"blocks\" (\"target_account_id\"); CREATE INDEX CONCURRENTLY \"index_mutes_on_target_account_id\" ON \"mutes\" (\"target_account_id\"); CREATE INDEX CONCURRENTLY \"index_notifications_on_from_account_id\" ON \"notifications\" (\"from_account_id\"); CREATE INDEX CONCURRENTLY \"index_accounts_on_moved_to_account_id\" ON \"accounts\" (\"moved_to_account_id\"); CREATE INDEX CONCURRENTLY \"index_statuses_on_in_reply_to_account_id\" ON \"statuses\" (\"in_reply_to_account_id\"); CREATE INDEX CONCURRENTLY \"index_session_activations_on_access_token_id\" ON \"session_activations\" (\"access_token_id\"); CREATE INDEX CONCURRENTLY \"index_oauth_access_grants_on_resource_owner_id\" ON \"oauth_access_grants\" (\"resource_owner_id\")",
    },
    Migration {
        version: 20180831171112,
        sql: "CREATE TABLE \"bookmarks\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"status_id\" bigint NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE INDEX \"index_bookmarks_on_account_id\" ON \"bookmarks\" (\"account_id\"); CREATE INDEX \"index_bookmarks_on_status_id\" ON \"bookmarks\" (\"status_id\"); ALTER TABLE \"bookmarks\" ADD CONSTRAINT \"fk_rails_9f6ac182a6\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"bookmarks\" ADD CONSTRAINT \"fk_rails_11207ffcfd\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE; CREATE UNIQUE INDEX \"index_bookmarks_on_account_id_and_status_id\" ON \"bookmarks\" (\"account_id\", \"status_id\")",
    },
    Migration {
        version: 20180929222014,
        sql: "CREATE TABLE \"account_conversations\" (\"id\" bigserial primary key, \"account_id\" bigint, \"conversation_id\" bigint, \"participant_account_ids\" bigint[] DEFAULT '{}' NOT NULL, \"status_ids\" bigint[] DEFAULT '{}' NOT NULL, \"last_status_id\" bigint DEFAULT NULL, \"lock_version\" integer DEFAULT 0 NOT NULL, CONSTRAINT \"fk_rails_6f5278b6e9\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_1491654f9f\"\nFOREIGN KEY (\"conversation_id\")\n  REFERENCES \"conversations\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_conversations_on_account_id\" ON \"account_conversations\" (\"account_id\"); CREATE INDEX \"index_account_conversations_on_conversation_id\" ON \"account_conversations\" (\"conversation_id\"); CREATE UNIQUE INDEX \"index_unique_conversations\" ON \"account_conversations\" (\"account_id\", \"conversation_id\", \"participant_account_ids\")",
    },
    Migration {
        version: 20181007025445,
        sql: "CREATE TABLE \"pghero_space_stats\" (\"id\" bigserial primary key, \"database\" text, \"schema\" text, \"relation\" text, \"size\" bigint, \"captured_at\" timestamp); CREATE INDEX \"index_pghero_space_stats_on_database_and_captured_at\" ON \"pghero_space_stats\" (\"database\", \"captured_at\")",
    },
    Migration {
        version: 20181010141500,
        sql: "ALTER TABLE \"mentions\" ADD \"silent\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20181017170937,
        sql: "ALTER TABLE \"domain_blocks\" ADD \"reject_reports\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20181018205649,
        sql: "ALTER TABLE \"account_conversations\" ADD \"unread\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20181024224956,
        sql: "",
    },
    Migration {
        version: 20181026034033,
        sql: "",
    },
    Migration {
        version: 20181116165755,
        sql: "CREATE TABLE \"account_stats\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"statuses_count\" bigint DEFAULT 0 NOT NULL, \"following_count\" bigint DEFAULT 0 NOT NULL, \"followers_count\" bigint DEFAULT 0 NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_215bb31ff1\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_account_stats_on_account_id\" ON \"account_stats\" (\"account_id\")",
    },
    Migration {
        version: 20181116173541,
        sql: "INSERT INTO account_stats (account_id, statuses_count, following_count, followers_count, created_at, updated_at) SELECT id, statuses_count, following_count, followers_count, created_at, updated_at FROM accounts ON CONFLICT (account_id) DO UPDATE SET statuses_count = EXCLUDED.statuses_count, following_count = EXCLUDED.following_count, followers_count = EXCLUDED.followers_count",
    },
    Migration {
        version: 20181127130500,
        sql: "ALTER TABLE \"identities\" ADD \"id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_a53474ce58fb()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"id_cm\" := NEW.\"id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_a53474ce58fb\nBEFORE INSERT OR UPDATE\nON \"identities\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_a53474ce58fb(); UPDATE \"identities\" SET \"id_cm\" = \"identities\".\"id\"; ALTER TABLE \"identities\" ALTER COLUMN \"id_cm\" SET NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_identities_on_id_cm\" ON \"identities\" (\"id_cm\"); ALTER SEQUENCE identities_id_seq OWNED BY identities.id_cm; DROP TRIGGER IF EXISTS trigger_a53474ce58fb ON identities; DROP FUNCTION IF EXISTS trigger_a53474ce58fb(); ALTER TABLE \"identities\" DROP COLUMN \"id\"; ALTER TABLE \"identities\" RENAME COLUMN \"id_cm\" TO \"id\"; ALTER INDEX \"index_identities_on_id_cm\" RENAME TO \"index_identities_on_id\"; ALTER TABLE \"identities\" ALTER COLUMN \"id\" SET DEFAULT nextval('identities_id_seq'::regclass); ALTER TABLE identities ADD PRIMARY KEY USING INDEX index_identities_on_id; ALTER TABLE \"identities\" ADD \"user_id_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_690217b03fb5()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"user_id_cm\" := NEW.\"user_id\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_690217b03fb5\nBEFORE INSERT OR UPDATE\nON \"identities\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_690217b03fb5(); UPDATE \"identities\" SET \"user_id_cm\" = \"identities\".\"user_id\"; CREATE INDEX CONCURRENTLY \"index_identities_on_user_id_cm\" ON \"identities\" USING btree (\"user_id_cm\"); ALTER TABLE identities\nADD CONSTRAINT fk_20f416f9f9\nFOREIGN KEY (user_id_cm)\nREFERENCES users (id)\nON DELETE CASCADE\nNOT VALID; ALTER TABLE identities VALIDATE CONSTRAINT fk_20f416f9f9; DROP TRIGGER IF EXISTS trigger_690217b03fb5 ON identities; DROP FUNCTION IF EXISTS trigger_690217b03fb5(); ALTER TABLE \"identities\" DROP COLUMN \"user_id\"; ALTER TABLE \"identities\" RENAME COLUMN \"user_id_cm\" TO \"user_id\"; ALTER INDEX \"index_identities_on_user_id_cm\" RENAME TO \"index_identities_on_user_id\"; ALTER TABLE identities RENAME CONSTRAINT fk_20f416f9f9 TO fk_bea040f377",
    },
    Migration {
        version: 20181127165847,
        sql: "ALTER TABLE \"lists\" ADD \"replies_policy\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20181203003808,
        sql: "CREATE TABLE \"accounts_tags\" (\"account_id\" bigint NOT NULL, \"tag_id\" bigint NOT NULL); CREATE INDEX \"index_accounts_tags_on_account_id_and_tag_id\" ON \"accounts_tags\" (\"account_id\", \"tag_id\"); CREATE UNIQUE INDEX \"index_accounts_tags_on_tag_id_and_account_id\" ON \"accounts_tags\" (\"tag_id\", \"account_id\")",
    },
    Migration {
        version: 20181203021853,
        sql: "ALTER TABLE \"accounts\" ADD \"discoverable\" boolean",
    },
    Migration {
        version: 20181204193439,
        sql: "ALTER TABLE \"account_stats\" ADD \"last_status_at\" timestamp",
    },
    Migration {
        version: 20181204215309,
        sql: "CREATE TABLE \"account_tag_stats\" (\"id\" bigserial primary key, \"tag_id\" bigint NOT NULL, \"accounts_count\" bigint DEFAULT 0 NOT NULL, \"hidden\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_1fa34bab2d\"\nFOREIGN KEY (\"tag_id\")\n  REFERENCES \"tags\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_account_tag_stats_on_tag_id\" ON \"account_tag_stats\" (\"tag_id\")",
    },
    Migration {
        version: 20181207011115,
        sql: "UPDATE custom_emojis SET domain = lower(domain) WHERE domain IS NOT NULL",
    },
    Migration {
        version: 20181213184704,
        sql: "CREATE TABLE \"account_warnings\" (\"id\" bigserial primary key, \"account_id\" bigint, \"target_account_id\" bigint, \"action\" integer DEFAULT 0 NOT NULL, \"text\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_a65a1bf71b\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL, CONSTRAINT \"fk_rails_a7ebbb1e37\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_warnings_on_account_id\" ON \"account_warnings\" (\"account_id\"); CREATE INDEX \"index_account_warnings_on_target_account_id\" ON \"account_warnings\" (\"target_account_id\")",
    },
    Migration {
        version: 20181213185533,
        sql: "CREATE TABLE \"account_warning_presets\" (\"id\" bigserial primary key, \"text\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20181219235220,
        sql: "ALTER TABLE \"users\" ADD \"created_by_application_id\" bigint; ALTER TABLE \"users\" ADD CONSTRAINT \"fk_rails_ecc9536e7c\"\nFOREIGN KEY (\"created_by_application_id\")\n  REFERENCES \"oauth_applications\" (\"id\")\n ON DELETE SET NULL; CREATE INDEX CONCURRENTLY \"index_users_on_created_by_application_id\" ON \"users\" (\"created_by_application_id\")",
    },
    Migration {
        version: 20181226021420,
        sql: "ALTER TABLE \"accounts\" ADD \"also_known_as\" character varying[]",
    },
    Migration {
        version: 20190103124649,
        sql: "CREATE TABLE \"scheduled_statuses\" (\"id\" bigserial primary key, \"account_id\" bigint, \"scheduled_at\" timestamp, \"params\" jsonb, CONSTRAINT \"fk_rails_23bd9018f9\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_scheduled_statuses_on_account_id\" ON \"scheduled_statuses\" (\"account_id\"); CREATE INDEX \"index_scheduled_statuses_on_scheduled_at\" ON \"scheduled_statuses\" (\"scheduled_at\")",
    },
    Migration {
        version: 20190103124754,
        sql: "ALTER TABLE \"media_attachments\" ADD \"scheduled_status_id\" bigint; ALTER TABLE \"media_attachments\" ADD CONSTRAINT \"fk_rails_31fc5aeef1\"\nFOREIGN KEY (\"scheduled_status_id\")\n  REFERENCES \"scheduled_statuses\" (\"id\")\n ON DELETE SET NULL; CREATE INDEX CONCURRENTLY \"index_media_attachments_on_scheduled_status_id\" ON \"media_attachments\" (\"scheduled_status_id\")",
    },
    Migration {
        version: 20190117114553,
        sql: "CREATE TABLE \"tombstones\" (\"id\" bigserial primary key, \"account_id\" bigint, \"uri\" character varying NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_f95b861449\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_tombstones_on_account_id\" ON \"tombstones\" (\"account_id\"); CREATE INDEX \"index_tombstones_on_uri\" ON \"tombstones\" (\"uri\")",
    },
    Migration {
        version: 20190201012802,
        sql: "ALTER TABLE \"imports\" ADD \"overwrite\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20190203180359,
        sql: "CREATE TABLE \"featured_tags\" (\"id\" bigserial primary key, \"account_id\" bigint, \"tag_id\" bigint, \"statuses_count\" bigint DEFAULT 0 NOT NULL, \"last_status_at\" timestamp, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_174efcf15f\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_23a9055c7c\"\nFOREIGN KEY (\"tag_id\")\n  REFERENCES \"tags\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_featured_tags_on_account_id\" ON \"featured_tags\" (\"account_id\"); CREATE INDEX \"index_featured_tags_on_tag_id\" ON \"featured_tags\" (\"tag_id\")",
    },
    Migration {
        version: 20190225031541,
        sql: "CREATE TABLE \"polls\" (\"id\" bigserial primary key, \"account_id\" bigint, \"status_id\" bigint, \"expires_at\" timestamp, \"options\" character varying[] DEFAULT '{}' NOT NULL, \"cached_tallies\" bigint[] DEFAULT '{}' NOT NULL, \"multiple\" boolean DEFAULT FALSE NOT NULL, \"hide_totals\" boolean DEFAULT FALSE NOT NULL, \"votes_count\" bigint DEFAULT 0 NOT NULL, \"last_fetched_at\" timestamp, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_5b19a0c011\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_3e0d9f1115\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_polls_on_account_id\" ON \"polls\" (\"account_id\"); CREATE INDEX \"index_polls_on_status_id\" ON \"polls\" (\"status_id\")",
    },
    Migration {
        version: 20190225031625,
        sql: "CREATE TABLE \"poll_votes\" (\"id\" bigserial primary key, \"account_id\" bigint, \"poll_id\" bigint, \"choice\" integer DEFAULT 0 NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_b6c18cf44a\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a6e6974b7e\"\nFOREIGN KEY (\"poll_id\")\n  REFERENCES \"polls\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_poll_votes_on_account_id\" ON \"poll_votes\" (\"account_id\"); CREATE INDEX \"index_poll_votes_on_poll_id\" ON \"poll_votes\" (\"poll_id\")",
    },
    Migration {
        version: 20190226003449,
        sql: "ALTER TABLE \"statuses\" ADD \"poll_id\" bigint",
    },
    Migration {
        version: 20190304152020,
        sql: "ALTER TABLE \"poll_votes\" ADD \"uri\" character varying",
    },
    Migration {
        version: 20190306145741,
        sql: "ALTER TABLE \"polls\" ADD \"lock_version\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20190307234537,
        sql: "ALTER TABLE \"users\" ADD \"approved\" bool DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20190314181829,
        sql: "INSERT INTO settings (var, value, thing_type, thing_id, created_at, updated_at) SELECT 'registrations_mode', 'none', 'User', 0, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP WHERE EXISTS (SELECT 1 FROM settings WHERE var = 'open_registrations' AND value IS NULL) AND NOT EXISTS (SELECT 1 FROM settings WHERE var = 'registrations_mode')",
    },
    Migration {
        version: 20190316190352,
        sql: "CREATE TABLE \"account_identity_proofs\" (\"id\" bigserial primary key, \"account_id\" bigint, \"provider\" character varying DEFAULT '' NOT NULL, \"provider_username\" character varying DEFAULT '' NOT NULL, \"token\" text DEFAULT '' NOT NULL, \"verified\" boolean DEFAULT FALSE NOT NULL, \"live\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_6a219ca385\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_identity_proofs_on_account_id\" ON \"account_identity_proofs\" (\"account_id\"); CREATE UNIQUE INDEX \"index_account_proofs_on_account_and_provider_and_username\" ON \"account_identity_proofs\" (\"account_id\", \"provider\", \"provider_username\")",
    },
    Migration {
        version: 20190317135723,
        sql: "ALTER TABLE \"reports\" ADD \"uri\" character varying",
    },
    Migration {
        version: 20190403141604,
        sql: "ALTER TABLE \"invites\" ADD \"comment\" text",
    },
    Migration {
        version: 20190409054914,
        sql: "CREATE TABLE \"user_invite_requests\" (\"id\" bigserial primary key, \"user_id\" bigint, \"text\" text, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_3773f15361\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_user_invite_requests_on_user_id\" ON \"user_invite_requests\" (\"user_id\")",
    },
    Migration {
        version: 20190420025523,
        sql: "ALTER TABLE \"media_attachments\" ADD \"blurhash\" character varying",
    },
    Migration {
        version: 20190509164208,
        sql: "ALTER TABLE \"tombstones\" ADD \"by_moderator\" boolean",
    },
    Migration {
        version: 20190511134027,
        sql: "ALTER TABLE \"accounts\" ADD \"silenced_at\" timestamp, ADD \"suspended_at\" timestamp; UPDATE accounts SET suspended_at = CURRENT_TIMESTAMP WHERE suspended = true AND suspended_at IS NULL; UPDATE accounts SET silenced_at = CURRENT_TIMESTAMP WHERE silenced = true AND silenced_at IS NULL",
    },
    Migration {
        version: 20190529143559,
        sql: "INSERT INTO settings (thing_type, thing_id, var, value, created_at, updated_at) SELECT 'User', id, 'advanced_layout', '--- true\\n', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP FROM users WHERE current_sign_in_at >= CURRENT_TIMESTAMP - INTERVAL '1 month' AND NOT EXISTS (SELECT 1 FROM settings s WHERE s.thing_type = 'User' AND s.thing_id = users.id AND s.var = 'advanced_layout')",
    },
    Migration {
        version: 20190627222225,
        sql: "CREATE TABLE \"custom_emoji_categories\" (\"id\" bigserial primary key, \"name\" character varying, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_custom_emoji_categories_on_name\" ON \"custom_emoji_categories\" (\"name\")",
    },
    Migration {
        version: 20190627222826,
        sql: "ALTER TABLE \"custom_emojis\" ADD \"category_id\" bigint",
    },
    Migration {
        version: 20190701022101,
        sql: "ALTER TABLE \"accounts\" ADD \"trust_level\" integer",
    },
    Migration {
        version: 20190705002136,
        sql: "CREATE TABLE \"domain_allows\" (\"id\" bigserial primary key, \"domain\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_domain_allows_on_domain\" ON \"domain_allows\" (\"domain\")",
    },
    Migration {
        version: 20190715164535,
        sql: "",
    },
    Migration {
        version: 20190726175042,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY index_tags_on_name_lower ON tags (lower(name)); DROP INDEX  \"index_tags_on_name\"; DROP INDEX  \"hashtag_search_index\"",
    },
    Migration {
        version: 20190729185330,
        sql: "ALTER TABLE \"tags\" ADD \"score\" int",
    },
    Migration {
        version: 20190805123746,
        sql: "ALTER TABLE \"tags\" ADD \"usable\" boolean, ADD \"trendable\" boolean, ADD \"listable\" boolean, ADD \"reviewed_at\" timestamp, ADD \"requested_review_at\" timestamp",
    },
    Migration {
        version: 20190807135426,
        sql: "ALTER TABLE \"domain_blocks\" ADD \"private_comment\" text, ADD \"public_comment\" text",
    },
    Migration {
        version: 20190815225426,
        sql: "ALTER TABLE \"tags\" ADD \"last_status_at\" timestamp, ADD \"last_trend_at\" timestamp",
    },
    Migration {
        version: 20190819134503,
        sql: "ALTER TABLE \"statuses\" ADD \"deleted_at\" timestamp",
    },
    Migration {
        version: 20190820003045,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_20190820\" ON \"statuses\" (\"account_id\", \"id\" DESC, \"visibility\", \"updated_at\") WHERE deleted_at IS NULL; DROP INDEX  \"index_statuses_20180106\"",
    },
    Migration {
        version: 20190823221802,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_local_20190824\" ON \"statuses\" (\"id\" DESC, \"account_id\") WHERE (local OR (uri IS NULL)) AND deleted_at IS NULL AND visibility = 0 AND reblog_of_id IS NULL AND ((NOT reply) OR (in_reply_to_account_id = account_id))",
    },
    Migration {
        version: 20190901035623,
        sql: "ALTER TABLE \"tags\" ADD \"max_score\" float, ADD \"max_score_at\" timestamp",
    },
    Migration {
        version: 20190904222339,
        sql: "CREATE TABLE \"markers\" (\"id\" bigserial primary key, \"user_id\" bigint, \"timeline\" character varying DEFAULT '' NOT NULL, \"last_read_id\" bigint DEFAULT 0 NOT NULL, \"lock_version\" integer DEFAULT 0 NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_a7009bc2b6\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_markers_on_user_id\" ON \"markers\" (\"user_id\"); CREATE UNIQUE INDEX \"index_markers_on_user_id_and_timeline\" ON \"markers\" (\"user_id\", \"timeline\")",
    },
    Migration {
        version: 20190914202517,
        sql: "CREATE TABLE \"account_migrations\" (\"id\" bigserial primary key, \"account_id\" bigint, \"acct\" character varying DEFAULT '' NOT NULL, \"followers_count\" bigint DEFAULT 0 NOT NULL, \"target_account_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_c9f701caaf\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_d9a8dad070\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL); CREATE INDEX \"index_account_migrations_on_account_id\" ON \"account_migrations\" (\"account_id\"); CREATE INDEX \"index_account_migrations_on_target_account_id\" ON \"account_migrations\" (\"target_account_id\")",
    },
    Migration {
        version: 20190915194355,
        sql: "CREATE TABLE \"account_aliases\" (\"id\" bigserial primary key, \"account_id\" bigint, \"acct\" character varying DEFAULT '' NOT NULL, \"uri\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_fc91575d08\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_aliases_on_account_id\" ON \"account_aliases\" (\"account_id\")",
    },
    Migration {
        version: 20190917213523,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_users_on_remember_token\" ON \"users\" (\"remember_token\")",
    },
    Migration {
        version: 20190927232842,
        sql: "ALTER TABLE \"polls\" ADD \"voters_count\" bigint",
    },
    Migration {
        version: 20191001213028,
        sql: "ALTER TABLE \"account_stats\" ADD \"lock_version\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20191007013357,
        sql: "UPDATE users SET locale = 'pt-PT' WHERE locale = 'pt'",
    },
    Migration {
        version: 20191031163205,
        sql: "ALTER TABLE \"list_accounts\" ALTER COLUMN \"follow_id\" DROP NOT NULL",
    },
    Migration {
        version: 20191212003415,
        sql: "ALTER TABLE \"backups\" ADD \"dump_file_size_cm\" bigint; CREATE OR REPLACE FUNCTION trigger_33ba1e2e83b7()\nRETURNS trigger AS\n$BODY$\nBEGIN\n  NEW.\"dump_file_size_cm\" := NEW.\"dump_file_size\";\n  RETURN NEW;\nEND;\n$BODY$\nLANGUAGE 'plpgsql'\nVOLATILE; CREATE TRIGGER trigger_33ba1e2e83b7\nBEFORE INSERT OR UPDATE\nON \"backups\"\nFOR EACH ROW\nEXECUTE PROCEDURE trigger_33ba1e2e83b7(); UPDATE \"backups\" SET \"dump_file_size_cm\" = \"backups\".\"dump_file_size\"; DROP TRIGGER IF EXISTS trigger_33ba1e2e83b7 ON backups; DROP FUNCTION IF EXISTS trigger_33ba1e2e83b7(); ALTER TABLE \"backups\" DROP COLUMN \"dump_file_size\"; ALTER TABLE \"backups\" RENAME COLUMN \"dump_file_size_cm\" TO \"dump_file_size\"",
    },
    Migration {
        version: 20191212163405,
        sql: "ALTER TABLE \"accounts\" ADD \"hide_collections\" boolean",
    },
    Migration {
        version: 20191218153258,
        sql: "CREATE TABLE \"announcements\" (\"id\" bigserial primary key, \"text\" text DEFAULT '' NOT NULL, \"published\" boolean DEFAULT FALSE NOT NULL, \"all_day\" boolean DEFAULT FALSE NOT NULL, \"scheduled_at\" timestamp, \"starts_at\" timestamp, \"ends_at\" timestamp, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20200113125135,
        sql: "CREATE TABLE \"announcement_mutes\" (\"id\" bigserial primary key, \"account_id\" bigint, \"announcement_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_9c99f8e835\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_e35401adf1\"\nFOREIGN KEY (\"announcement_id\")\n  REFERENCES \"announcements\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_announcement_mutes_on_account_id\" ON \"announcement_mutes\" (\"account_id\"); CREATE INDEX \"index_announcement_mutes_on_announcement_id\" ON \"announcement_mutes\" (\"announcement_id\"); CREATE UNIQUE INDEX \"index_announcement_mutes_on_account_id_and_announcement_id\" ON \"announcement_mutes\" (\"account_id\", \"announcement_id\")",
    },
    Migration {
        version: 20200114113335,
        sql: "CREATE TABLE \"announcement_reactions\" (\"id\" bigserial primary key, \"account_id\" bigint, \"announcement_id\" bigint, \"name\" character varying DEFAULT '' NOT NULL, \"custom_emoji_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_7444ad831f\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a1226eaa5c\"\nFOREIGN KEY (\"announcement_id\")\n  REFERENCES \"announcements\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_b742c91c0e\"\nFOREIGN KEY (\"custom_emoji_id\")\n  REFERENCES \"custom_emojis\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_announcement_reactions_on_account_id\" ON \"announcement_reactions\" (\"account_id\"); CREATE INDEX \"index_announcement_reactions_on_announcement_id\" ON \"announcement_reactions\" (\"announcement_id\"); CREATE INDEX \"index_announcement_reactions_on_custom_emoji_id\" ON \"announcement_reactions\" (\"custom_emoji_id\"); CREATE UNIQUE INDEX \"index_announcement_reactions_on_account_id_and_announcement_id\" ON \"announcement_reactions\" (\"account_id\", \"announcement_id\", \"name\")",
    },
    Migration {
        version: 20200119112504,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_public_20200119\" ON \"statuses\" (\"id\" DESC, \"account_id\") WHERE deleted_at IS NULL AND visibility = 0 AND reblog_of_id IS NULL AND ((NOT reply) OR (in_reply_to_account_id = account_id))",
    },
    Migration {
        version: 20200126203551,
        sql: "ALTER TABLE \"announcements\" ADD \"published_at\" timestamp",
    },
    Migration {
        version: 20200306035625,
        sql: "ALTER TABLE \"media_attachments\" ADD \"processing\" integer",
    },
    Migration {
        version: 20200309150742,
        sql: "ALTER TABLE \"reports\" ADD \"forwarded\" boolean",
    },
    Migration {
        version: 20200312144258,
        sql: "ALTER TABLE \"account_warning_presets\" ADD \"title\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20200312162302,
        sql: "ALTER TABLE \"announcements\" ADD \"status_ids\" bigint[]",
    },
    Migration {
        version: 20200312185443,
        sql: "ALTER TABLE \"email_domain_blocks\" ADD \"parent_id\" bigint DEFAULT NULL; ALTER TABLE \"email_domain_blocks\" ADD CONSTRAINT \"fk_rails_408efe0a15\"\nFOREIGN KEY (\"parent_id\")\n  REFERENCES \"email_domain_blocks\" (\"id\")\n ON DELETE CASCADE",
    },
    Migration {
        version: 20200317021758,
        sql: "ALTER TABLE \"mutes\" ADD \"expires_at\" timestamp",
    },
    Migration {
        version: 20200407201300,
        sql: "CREATE TABLE \"unavailable_domains\" (\"id\" bigserial primary key, \"domain\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL); CREATE UNIQUE INDEX \"index_unavailable_domains_on_domain\" ON \"unavailable_domains\" (\"domain\")",
    },
    Migration {
        version: 20200407202420,
        sql: "",
    },
    Migration {
        version: 20200417125749,
        sql: "ALTER TABLE \"preview_cards\" ADD \"image_storage_schema_version\" integer; ALTER TABLE \"accounts\" ADD \"avatar_storage_schema_version\" integer, ADD \"header_storage_schema_version\" integer; ALTER TABLE \"media_attachments\" ADD \"file_storage_schema_version\" integer; ALTER TABLE \"custom_emojis\" ADD \"image_storage_schema_version\" integer",
    },
    Migration {
        version: 20200508212852,
        sql: "",
    },
    Migration {
        version: 20200510110808,
        sql: "",
    },
    Migration {
        version: 20200510181721,
        sql: "DROP INDEX  IF EXISTS \"index_account_conversations_on_account_id\"; DROP INDEX  IF EXISTS \"index_account_identity_proofs_on_account_id\"; DROP INDEX  \"index_account_pins_on_account_id\"; DROP INDEX  \"index_announcement_mutes_on_account_id\"; DROP INDEX  \"index_announcement_reactions_on_account_id\"; DROP INDEX  \"index_bookmarks_on_account_id\"; DROP INDEX  \"index_markers_on_user_id\"",
    },
    Migration {
        version: 20200516180352,
        sql: "CREATE TABLE \"devices\" (\"id\" bigserial primary key, \"access_token_id\" bigint, \"account_id\" bigint, \"device_id\" character varying DEFAULT '' NOT NULL, \"name\" character varying DEFAULT '' NOT NULL, \"fingerprint_key\" text DEFAULT '' NOT NULL, \"identity_key\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_393f74df68\"\nFOREIGN KEY (\"access_token_id\")\n  REFERENCES \"oauth_access_tokens\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a796b75798\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_devices_on_access_token_id\" ON \"devices\" (\"access_token_id\"); CREATE INDEX \"index_devices_on_account_id\" ON \"devices\" (\"account_id\")",
    },
    Migration {
        version: 20200516183822,
        sql: "CREATE TABLE \"one_time_keys\" (\"id\" bigserial primary key, \"device_id\" bigint, \"key_id\" character varying DEFAULT '' NOT NULL, \"key\" text DEFAULT '' NOT NULL, \"signature\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_d3edd8c878\"\nFOREIGN KEY (\"device_id\")\n  REFERENCES \"devices\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_one_time_keys_on_device_id\" ON \"one_time_keys\" (\"device_id\"); CREATE INDEX \"index_one_time_keys_on_key_id\" ON \"one_time_keys\" (\"key_id\")",
    },
    Migration {
        version: 20200518083523,
        sql: "CREATE TABLE \"encrypted_messages\" (\"id\" bigserial primary key, \"device_id\" bigint, \"from_account_id\" bigint, \"from_device_id\" character varying DEFAULT '' NOT NULL, \"type\" integer DEFAULT 0 NOT NULL, \"body\" text DEFAULT '' NOT NULL, \"digest\" text DEFAULT '' NOT NULL, \"message_franking\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_a83e4df7ae\"\nFOREIGN KEY (\"device_id\")\n  REFERENCES \"devices\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a42ad0f8d5\"\nFOREIGN KEY (\"from_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_encrypted_messages_on_device_id\" ON \"encrypted_messages\" (\"device_id\"); CREATE INDEX \"index_encrypted_messages_on_from_account_id\" ON \"encrypted_messages\" (\"from_account_id\")",
    },
    Migration {
        version: 20200521180606,
        sql: "ALTER TABLE encrypted_messages ALTER COLUMN id SET DEFAULT timestamp_id('encrypted_messages')",
    },
    Migration {
        version: 20200529214050,
        sql: "ALTER TABLE \"accounts\" ADD \"devices_url\" character varying",
    },
    Migration {
        version: 20200601222558,
        sql: "CREATE TABLE \"system_keys\" (\"id\" bigserial primary key, \"key\" bytea, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20200605155027,
        sql: "ALTER TABLE \"preview_cards\" ADD \"blurhash\" character varying",
    },
    Migration {
        version: 20200608113046,
        sql: "ALTER TABLE \"users\" ADD \"sign_in_token\" character varying, ADD \"sign_in_token_sent_at\" timestamp",
    },
    Migration {
        version: 20200614002136,
        sql: "ALTER TABLE \"accounts\" ADD \"sensitized_at\" timestamp",
    },
    Migration {
        version: 20200620164023,
        sql: "DO $$ BEGIN IF to_regclass('old_index_accounts_on_username_and_domain_lower') IS NOT NULL AND to_regclass('index_accounts_on_username_and_domain_lower') IS NOT NULL THEN DROP INDEX index_accounts_on_username_and_domain_lower; ELSIF to_regclass('index_accounts_on_username_and_domain_lower') IS NOT NULL THEN ALTER INDEX index_accounts_on_username_and_domain_lower RENAME TO old_index_accounts_on_username_and_domain_lower; END IF; END $$; CREATE UNIQUE INDEX CONCURRENTLY \"index_accounts_on_username_and_domain_lower\" ON \"accounts\" (lower (username), COALESCE(lower(domain), '')); DROP INDEX IF EXISTS \"old_index_accounts_on_username_and_domain_lower\"",
    },
    Migration {
        version: 20200622213645,
        sql: "ALTER TABLE media_attachments ALTER COLUMN id SET DEFAULT timestamp_id('media_attachments'); DO $$\n  BEGIN\n    CREATE SEQUENCE \"statuses_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"media_attachments_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"encrypted_messages_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql",
    },
    Migration {
        version: 20200627125810,
        sql: "ALTER TABLE \"media_attachments\" ADD \"thumbnail_file_name\" character varying; ALTER TABLE \"media_attachments\" ADD \"thumbnail_content_type\" character varying; ALTER TABLE \"media_attachments\" ADD \"thumbnail_file_size\" integer; ALTER TABLE \"media_attachments\" ADD \"thumbnail_updated_at\" timestamp; ALTER TABLE \"media_attachments\" ADD \"thumbnail_remote_url\" character varying",
    },
    Migration {
        version: 20200628133322,
        sql: "CREATE TABLE \"account_notes\" (\"id\" bigserial primary key, \"account_id\" bigint, \"target_account_id\" bigint, \"comment\" text NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_4ee4503c69\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_2801b48f1a\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_notes_on_target_account_id\" ON \"account_notes\" (\"target_account_id\"); CREATE UNIQUE INDEX \"index_account_notes_on_account_id_and_target_account_id\" ON \"account_notes\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20200630190240,
        sql: "CREATE TABLE \"webauthn_credentials\" (\"id\" bigserial primary key, \"external_id\" character varying NOT NULL, \"public_key\" character varying NOT NULL, \"nickname\" character varying NOT NULL, \"sign_count\" bigint DEFAULT 0 NOT NULL, \"user_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_a4355aef77\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n); CREATE UNIQUE INDEX \"index_webauthn_credentials_on_external_id\" ON \"webauthn_credentials\" (\"external_id\"); CREATE INDEX \"index_webauthn_credentials_on_user_id\" ON \"webauthn_credentials\" (\"user_id\")",
    },
    Migration {
        version: 20200630190544,
        sql: "ALTER TABLE \"users\" ADD \"webauthn_id\" character varying",
    },
    Migration {
        version: 20200908193330,
        sql: "CREATE TABLE \"account_deletion_requests\" (\"id\" bigserial primary key, \"account_id\" bigint, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL, CONSTRAINT \"fk_rails_45bf2626b9\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_deletion_requests_on_account_id\" ON \"account_deletion_requests\" (\"account_id\")",
    },
    Migration {
        version: 20200917192924,
        sql: "ALTER TABLE \"follows\" ADD \"notify\" boolean DEFAULT FALSE NOT NULL; ALTER TABLE \"follow_requests\" ADD \"notify\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20200917193034,
        sql: "ALTER TABLE \"notifications\" ADD \"type\" character varying",
    },
    Migration {
        version: 20200917222316,
        sql: "CREATE INDEX CONCURRENTLY \"index_notifications_on_account_id_and_id_and_type\" ON \"notifications\" (\"account_id\", \"id\" DESC, \"type\")",
    },
    Migration {
        version: 20201008202037,
        sql: "CREATE TABLE \"ip_blocks\" (\"id\" bigserial primary key, \"ip\" inet DEFAULT '0.0.0.0' NOT NULL, \"severity\" integer DEFAULT 0 NOT NULL, \"expires_at\" timestamp, \"comment\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20201008220312,
        sql: "ALTER TABLE \"users\" ADD \"sign_up_ip\" inet",
    },
    Migration {
        version: 20201017233919,
        sql: "ALTER TABLE \"accounts\" ADD \"suspension_origin\" integer",
    },
    Migration {
        version: 20201206004238,
        sql: "CREATE MATERIALIZED VIEW \"instances\" AS\n  WITH domain_counts(domain, accounts_count)\nAS (\n  SELECT domain, COUNT(*) as accounts_count\n  FROM accounts\n  WHERE domain IS NOT NULL\n  GROUP BY domain\n)\nSELECT domain, accounts_count\nFROM domain_counts\nUNION\nSELECT domain_blocks.domain, COALESCE(domain_counts.accounts_count, 0)\nFROM domain_blocks\nLEFT OUTER JOIN domain_counts ON domain_counts.domain = domain_blocks.domain\nUNION\nSELECT domain_allows.domain, COALESCE(domain_counts.accounts_count, 0)\nFROM domain_allows\nLEFT OUTER JOIN domain_counts ON domain_counts.domain = domain_allows.domain; CREATE UNIQUE INDEX \"index_instances_on_domain\" ON \"instances\" (\"domain\")",
    },
    Migration {
        version: 20201218054746,
        sql: "ALTER TABLE \"domain_blocks\" ADD \"obfuscate\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20210221045109,
        sql: "CREATE TABLE \"rules\" (\"id\" bigserial primary key, \"priority\" integer DEFAULT 0 NOT NULL, \"deleted_at\" timestamp, \"text\" text DEFAULT '' NOT NULL, \"created_at\" timestamp NOT NULL, \"updated_at\" timestamp NOT NULL)",
    },
    Migration {
        version: 20210306164523,
        sql: "ALTER TABLE accounts ALTER COLUMN id SET DEFAULT timestamp_id('accounts'); DO $$\n  BEGIN\n    CREATE SEQUENCE \"statuses_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"media_attachments_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"accounts_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"encrypted_messages_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql",
    },
    Migration {
        version: 20210322164601,
        sql: "CREATE MATERIALIZED VIEW \"account_summaries\" AS\n  SELECT\n  accounts.id AS account_id,\n  mode() WITHIN GROUP (ORDER BY language ASC) AS language,\n  mode() WITHIN GROUP (ORDER BY sensitive ASC) AS sensitive\nFROM accounts\nCROSS JOIN LATERAL (\n  SELECT\n    statuses.account_id,\n    statuses.language,\n    statuses.sensitive\n  FROM statuses\n  WHERE statuses.account_id = accounts.id\n    AND statuses.deleted_at IS NULL\n  ORDER BY statuses.id DESC\n  LIMIT 20\n) t0\nWHERE accounts.suspended_at IS NULL\n  AND accounts.silenced_at IS NULL\n  AND accounts.moved_to_account_id IS NULL\n  AND accounts.discoverable = 't'\n  AND accounts.locked = 'f'\nGROUP BY accounts.id; CREATE UNIQUE INDEX \"index_account_summaries_on_account_id\" ON \"account_summaries\" (\"account_id\")",
    },
    Migration {
        version: 20210323114347,
        sql: "CREATE VIEW \"follow_recommendations\" AS SELECT\n  account_id,\n  sum(rank) AS rank,\n  array_agg(reason) AS reason\nFROM (\n  SELECT\n    accounts.id AS account_id,\n    count(follows.id) / (1.0 + count(follows.id)) AS rank,\n    'most_followed' AS reason\n  FROM follows\n  INNER JOIN accounts ON accounts.id = follows.target_account_id\n  INNER JOIN users ON users.account_id = follows.account_id\n  WHERE users.current_sign_in_at >= (now() - interval '30 days')\n    AND accounts.suspended_at IS NULL\n    AND accounts.moved_to_account_id IS NULL\n    AND accounts.silenced_at IS NULL\n    AND accounts.locked = 'f'\n    AND accounts.discoverable = 't'\n  GROUP BY accounts.id\n  HAVING count(follows.id) >= 5\n  UNION ALL\n  SELECT accounts.id AS account_id,\n         sum(status_stats.reblogs_count + status_stats.favourites_count) / (1.0 + sum(status_stats.reblogs_count + status_stats.favourites_count)) AS rank,\n         'most_interactions' AS reason\n  FROM status_stats\n  INNER JOIN statuses ON statuses.id = status_stats.status_id\n  INNER JOIN accounts ON accounts.id = statuses.account_id\n  WHERE statuses.id >= ((date_part('epoch', now() - interval '30 days') * 1000)::bigint << 16)\n    AND accounts.suspended_at IS NULL\n    AND accounts.moved_to_account_id IS NULL\n    AND accounts.silenced_at IS NULL\n    AND accounts.locked = 'f'\n    AND accounts.discoverable = 't'\n  GROUP BY accounts.id\n  HAVING sum(status_stats.reblogs_count + status_stats.favourites_count) >= 5\n) t0\nGROUP BY account_id\nORDER BY rank DESC",
    },
    Migration {
        version: 20210324171613,
        sql: "CREATE TABLE \"follow_recommendation_suppressions\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_dfb9a1dbe2\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_follow_recommendation_suppressions_on_account_id\" ON \"follow_recommendation_suppressions\" (\"account_id\")",
    },
    Migration {
        version: 20210416200740,
        sql: "CREATE TABLE \"canonical_email_blocks\" (\"id\" bigserial primary key, \"canonical_email_hash\" character varying DEFAULT '' NOT NULL, \"reference_account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_1ecb262096\"\nFOREIGN KEY (\"reference_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n); CREATE UNIQUE INDEX \"index_canonical_email_blocks_on_canonical_email_hash\" ON \"canonical_email_blocks\" (\"canonical_email_hash\"); CREATE INDEX \"index_canonical_email_blocks_on_reference_account_id\" ON \"canonical_email_blocks\" (\"reference_account_id\")",
    },
    Migration {
        version: 20210421121431,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY index_tags_on_name_lower_btree ON tags (lower(name) text_pattern_ops); DROP INDEX  \"index_tags_on_name_lower\"",
    },
    Migration {
        version: 20210425135952,
        sql: "CREATE INDEX CONCURRENTLY \"index_media_attachments_on_account_id_and_status_id\" ON \"media_attachments\" (\"account_id\", \"status_id\" DESC); DROP INDEX CONCURRENTLY \"index_media_attachments_on_account_id\"",
    },
    Migration {
        version: 20210505174616,
        sql: "DROP VIEW \"follow_recommendations\"; CREATE MATERIALIZED VIEW \"follow_recommendations\" AS\n  SELECT\n  account_id,\n  sum(rank) AS rank,\n  array_agg(reason) AS reason\nFROM (\n  SELECT\n    account_summaries.account_id AS account_id,\n    count(follows.id) / (1.0 + count(follows.id)) AS rank,\n    'most_followed' AS reason\n  FROM follows\n  INNER JOIN account_summaries ON account_summaries.account_id = follows.target_account_id\n  INNER JOIN users ON users.account_id = follows.account_id\n  LEFT OUTER JOIN follow_recommendation_suppressions ON follow_recommendation_suppressions.account_id = follows.target_account_id\n  WHERE users.current_sign_in_at >= (now() - interval '30 days')\n    AND account_summaries.sensitive = 'f'\n    AND follow_recommendation_suppressions.id IS NULL\n  GROUP BY account_summaries.account_id\n  HAVING count(follows.id) >= 5\n  UNION ALL\n  SELECT account_summaries.account_id AS account_id,\n         sum(status_stats.reblogs_count + status_stats.favourites_count) / (1.0 + sum(status_stats.reblogs_count + status_stats.favourites_count)) AS rank,\n         'most_interactions' AS reason\n  FROM status_stats\n  INNER JOIN statuses ON statuses.id = status_stats.status_id\n  INNER JOIN account_summaries ON account_summaries.account_id = statuses.account_id\n  LEFT OUTER JOIN follow_recommendation_suppressions ON follow_recommendation_suppressions.account_id = statuses.account_id\n  WHERE statuses.id >= ((date_part('epoch', now() - interval '30 days') * 1000)::bigint << 16)\n    AND account_summaries.sensitive = 'f'\n    AND follow_recommendation_suppressions.id IS NULL\n  GROUP BY account_summaries.account_id\n  HAVING sum(status_stats.reblogs_count + status_stats.favourites_count) >= 5\n) t0\nGROUP BY account_id\nORDER BY rank DESC; CREATE UNIQUE INDEX \"index_follow_recommendations_on_account_id\" ON \"follow_recommendations\" (\"account_id\")",
    },
    Migration {
        version: 20210609202149,
        sql: "CREATE TABLE \"login_activities\" (\"id\" bigserial primary key, \"user_id\" bigint NOT NULL, \"authentication_method\" character varying, \"provider\" character varying, \"success\" boolean, \"failure_reason\" character varying, \"ip\" inet, \"user_agent\" character varying, \"created_at\" timestamp, CONSTRAINT \"fk_rails_e4b6396b41\"\nFOREIGN KEY (\"user_id\")\n  REFERENCES \"users\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_login_activities_on_user_id\" ON \"login_activities\" (\"user_id\")",
    },
    Migration {
        version: 20210616214526,
        sql: "CREATE VIEW \"user_ips\" AS SELECT\n  user_id,\n  ip,\n  max(used_at) AS used_at\nFROM (\n  SELECT\n    id AS user_id,\n    sign_up_ip AS ip,\n    created_at AS used_at\n  FROM users\n  WHERE sign_up_ip IS NOT NULL\n  UNION ALL\n  SELECT\n    user_id,\n    ip,\n    updated_at\n  FROM session_activations\n  UNION ALL\n  SELECT\n    user_id,\n    ip,\n    created_at\n  FROM login_activities\n  WHERE success = 't'\n) AS t0\nGROUP BY user_id, ip",
    },
    Migration {
        version: 20210621221010,
        sql: "ALTER TABLE \"users\" ADD \"skip_sign_in_token\" boolean",
    },
    Migration {
        version: 20210630000137,
        sql: "ALTER TABLE canonical_email_blocks DROP CONSTRAINT fk_rails_1ecb262096, ADD CONSTRAINT fk_rails_1ecb262096 FOREIGN KEY (reference_account_id) REFERENCES accounts(id) ON DELETE CASCADE",
    },
    Migration {
        version: 20210722120340,
        sql: "CREATE TABLE \"account_statuses_cleanup_policies\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"enabled\" boolean DEFAULT TRUE NOT NULL, \"min_status_age\" integer DEFAULT 1209600 NOT NULL, \"keep_direct\" boolean DEFAULT TRUE NOT NULL, \"keep_pinned\" boolean DEFAULT TRUE NOT NULL, \"keep_polls\" boolean DEFAULT FALSE NOT NULL, \"keep_media\" boolean DEFAULT FALSE NOT NULL, \"keep_self_fav\" boolean DEFAULT TRUE NOT NULL, \"keep_self_bookmark\" boolean DEFAULT TRUE NOT NULL, \"min_favs\" integer, \"min_reblogs\" integer, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_23d5f73cfe\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_statuses_cleanup_policies_on_account_id\" ON \"account_statuses_cleanup_policies\" (\"account_id\")",
    },
    Migration {
        version: 20210904215403,
        sql: "ALTER TABLE \"statuses\" ADD \"edited_at\" timestamp",
    },
    Migration {
        version: 20210908220918,
        sql: "CREATE TABLE \"status_edits\" (\"id\" bigserial primary key, \"status_id\" bigint NOT NULL, \"account_id\" bigint, \"text\" text DEFAULT '' NOT NULL, \"spoiler_text\" text DEFAULT '' NOT NULL, \"media_attachments_changed\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_a960f234a0\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_dc8988c545\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL); CREATE INDEX \"index_status_edits_on_status_id\" ON \"status_edits\" (\"status_id\"); CREATE INDEX \"index_status_edits_on_account_id\" ON \"status_edits\" (\"account_id\")",
    },
    Migration {
        version: 20211031031021,
        sql: "CREATE TABLE \"preview_card_providers\" (\"id\" bigserial primary key, \"domain\" character varying DEFAULT '' NOT NULL, \"icon_file_name\" character varying, \"icon_content_type\" character varying, \"icon_file_size\" bigint, \"icon_updated_at\" timestamp, \"trendable\" boolean, \"reviewed_at\" timestamp, \"requested_review_at\" timestamp, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE UNIQUE INDEX \"index_preview_card_providers_on_domain\" ON \"preview_card_providers\" (\"domain\")",
    },
    Migration {
        version: 20211112011713,
        sql: "ALTER TABLE \"preview_cards\" ADD \"language\" character varying, ADD \"max_score\" float, ADD \"max_score_at\" timestamp",
    },
    Migration {
        version: 20211115032527,
        sql: "ALTER TABLE \"preview_cards\" ADD \"trendable\" boolean",
    },
    Migration {
        version: 20211123212714,
        sql: "ALTER TABLE \"preview_cards\" ADD \"link_type\" int",
    },
    Migration {
        version: 20211213040746,
        sql: "DROP MATERIALIZED VIEW \"follow_recommendations\"; DROP MATERIALIZED VIEW \"account_summaries\"; CREATE MATERIALIZED VIEW \"account_summaries\" AS\n  SELECT\n  accounts.id AS account_id,\n  mode() WITHIN GROUP (ORDER BY language ASC) AS language,\n  mode() WITHIN GROUP (ORDER BY sensitive ASC) AS sensitive\nFROM accounts\nCROSS JOIN LATERAL (\n  SELECT\n    statuses.account_id,\n    statuses.language,\n    statuses.sensitive\n  FROM statuses\n  WHERE statuses.account_id = accounts.id\n    AND statuses.deleted_at IS NULL\n    AND statuses.reblog_of_id IS NULL\n  ORDER BY statuses.id DESC\n  LIMIT 20\n) t0\nWHERE accounts.suspended_at IS NULL\n  AND accounts.silenced_at IS NULL\n  AND accounts.moved_to_account_id IS NULL\n  AND accounts.discoverable = 't'\n  AND accounts.locked = 'f'\nGROUP BY accounts.id; CREATE UNIQUE INDEX \"index_account_summaries_on_account_id\" ON \"account_summaries\" (\"account_id\"); CREATE MATERIALIZED VIEW \"follow_recommendations\" AS\n  SELECT\n  account_id,\n  sum(rank) AS rank,\n  array_agg(reason) AS reason\nFROM (\n  SELECT\n    account_summaries.account_id AS account_id,\n    count(follows.id) / (1.0 + count(follows.id)) AS rank,\n    'most_followed' AS reason\n  FROM follows\n  INNER JOIN account_summaries ON account_summaries.account_id = follows.target_account_id\n  INNER JOIN users ON users.account_id = follows.account_id\n  LEFT OUTER JOIN follow_recommendation_suppressions ON follow_recommendation_suppressions.account_id = follows.target_account_id\n  WHERE users.current_sign_in_at >= (now() - interval '30 days')\n    AND account_summaries.sensitive = 'f'\n    AND follow_recommendation_suppressions.id IS NULL\n  GROUP BY account_summaries.account_id\n  HAVING count(follows.id) >= 5\n  UNION ALL\n  SELECT account_summaries.account_id AS account_id,\n         sum(status_stats.reblogs_count + status_stats.favourites_count) / (1.0 + sum(status_stats.reblogs_count + status_stats.favourites_count)) AS rank,\n         'most_interactions' AS reason\n  FROM status_stats\n  INNER JOIN statuses ON statuses.id = status_stats.status_id\n  INNER JOIN account_summaries ON account_summaries.account_id = statuses.account_id\n  LEFT OUTER JOIN follow_recommendation_suppressions ON follow_recommendation_suppressions.account_id = statuses.account_id\n  WHERE statuses.id >= ((date_part('epoch', now() - interval '30 days') * 1000)::bigint << 16)\n    AND account_summaries.sensitive = 'f'\n    AND follow_recommendation_suppressions.id IS NULL\n  GROUP BY account_summaries.account_id\n  HAVING sum(status_stats.reblogs_count + status_stats.favourites_count) >= 5\n) t0\nGROUP BY account_id\nORDER BY rank DESC; CREATE UNIQUE INDEX \"index_follow_recommendations_on_account_id\" ON \"follow_recommendations\" (\"account_id\")",
    },
    Migration {
        version: 20211231080958,
        sql: "ALTER TABLE \"reports\" ADD \"category\" int DEFAULT 0 NOT NULL; ALTER TABLE \"reports\" ADD \"action_taken_at\" timestamp, ADD \"rule_ids\" bigint[]; UPDATE reports SET action_taken_at = updated_at WHERE action_taken = true",
    },
    Migration {
        version: 20220105163928,
        sql: "DROP INDEX IF EXISTS mentions_status_id_index",
    },
    Migration {
        version: 20220115125126,
        sql: "ALTER TABLE \"account_warnings\" ADD \"report_id\" bigint; ALTER TABLE \"account_warnings\" ADD CONSTRAINT \"fk_rails_8f2bab4b16\"\nFOREIGN KEY (\"report_id\")\n  REFERENCES \"reports\" (\"id\")\n ON DELETE CASCADE; ALTER TABLE \"account_warnings\" ADD \"status_ids\" character varying[]",
    },
    Migration {
        version: 20220115125341,
        sql: "UPDATE account_warnings SET action = 1000 WHERE action = 1; UPDATE account_warnings SET action = 2000 WHERE action = 2; UPDATE account_warnings SET action = 3000 WHERE action = 3; UPDATE account_warnings SET action = 4000 WHERE action = 4",
    },
    Migration {
        version: 20220116202951,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_deleted_at\" ON \"statuses\" (\"deleted_at\") WHERE deleted_at IS NOT NULL",
    },
    Migration {
        version: 20220124141035,
        sql: "CREATE TABLE \"appeals\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"account_warning_id\" bigint NOT NULL, \"text\" text DEFAULT '' NOT NULL, \"approved_at\" timestamp, \"approved_by_account_id\" bigint, \"rejected_at\" timestamp, \"rejected_by_account_id\" bigint, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_ea84881569\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a99f14546e\"\nFOREIGN KEY (\"account_warning_id\")\n  REFERENCES \"account_warnings\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_9deb2f63ad\"\nFOREIGN KEY (\"approved_by_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL, CONSTRAINT \"fk_rails_501c3a6e13\"\nFOREIGN KEY (\"rejected_by_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL); CREATE INDEX \"index_appeals_on_account_id\" ON \"appeals\" (\"account_id\"); CREATE UNIQUE INDEX \"index_appeals_on_account_warning_id\" ON \"appeals\" (\"account_warning_id\"); CREATE INDEX \"index_appeals_on_approved_by_account_id\" ON \"appeals\" (\"approved_by_account_id\"); CREATE INDEX \"index_appeals_on_rejected_by_account_id\" ON \"appeals\" (\"rejected_by_account_id\")",
    },
    Migration {
        version: 20220202200743,
        sql: "ALTER TABLE \"accounts\" ADD \"trendable\" boolean, ADD \"reviewed_at\" timestamp, ADD \"requested_review_at\" timestamp",
    },
    Migration {
        version: 20220202200926,
        sql: "ALTER TABLE \"statuses\" ADD \"trendable\" boolean",
    },
    Migration {
        version: 20220210153119,
        sql: "ALTER TABLE \"account_warnings\" ADD \"overruled_at\" timestamp",
    },
    Migration {
        version: 20220224010024,
        sql: "ALTER TABLE \"email_domain_blocks\" ADD \"ips\" inet[], ADD \"last_refresh_at\" timestamp",
    },
    Migration {
        version: 20220227041951,
        sql: "ALTER TABLE \"oauth_access_tokens\" ADD \"last_used_at\" timestamp, ADD \"last_used_ip\" inet",
    },
    Migration {
        version: 20220302232632,
        sql: "ALTER TABLE \"statuses\" ADD \"ordered_media_attachment_ids\" bigint[]",
    },
    Migration {
        version: 20220303000827,
        sql: "ALTER TABLE \"status_edits\" ADD \"ordered_media_attachment_ids\" bigint[], ADD \"media_descriptions\" text[], ADD \"poll_options\" character varying[], ADD \"sensitive\" boolean",
    },
    Migration {
        version: 20220304195405,
        sql: "UPDATE accounts a SET hide_collections = CASE WHEN btrim(s.value) IN ('--- true', 'true') THEN true WHEN btrim(s.value) IN ('--- false', 'false') THEN false ELSE NULL END FROM settings s, users u WHERE u.id = s.thing_id AND u.account_id = a.id AND s.thing_type = 'User' AND s.var = 'hide_network'; DELETE FROM settings s USING users u WHERE u.id = s.thing_id AND s.thing_type = 'User' AND s.var = 'hide_network'",
    },
    Migration {
        version: 20220307094650,
        sql: "DELETE FROM featured_tags WHERE tag_id IS NULL; ALTER TABLE \"featured_tags\" ALTER COLUMN \"tag_id\" SET NOT NULL; DELETE FROM featured_tags WHERE account_id IS NULL; ALTER TABLE \"featured_tags\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20220309213005,
        sql: "UPDATE statuses s SET deleted_at = r.deleted_at FROM statuses r WHERE s.reblog_of_id = r.id AND r.deleted_at IS NOT NULL",
    },
    Migration {
        version: 20220316233212,
        sql: "UPDATE users SET locale = 'ckb' WHERE locale = 'ku'; UPDATE users SET locale = 'ku' WHERE locale = 'kmr'",
    },
    Migration {
        version: 20220428112511,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_account_id\" ON \"statuses\" (\"account_id\")",
    },
    Migration {
        version: 20220428112727,
        sql: "CREATE INDEX CONCURRENTLY \"index_status_pins_on_status_id\" ON \"status_pins\" (\"status_id\")",
    },
    Migration {
        version: 20220428114454,
        sql: "CREATE INDEX CONCURRENTLY \"index_reports_on_assigned_account_id\" ON \"reports\" (\"assigned_account_id\") WHERE assigned_account_id IS NOT NULL",
    },
    Migration {
        version: 20220428114902,
        sql: "CREATE INDEX CONCURRENTLY \"index_reports_on_action_taken_by_account_id\" ON \"reports\" (\"action_taken_by_account_id\") WHERE action_taken_by_account_id IS NOT NULL",
    },
    Migration {
        version: 20220606044941,
        sql: "CREATE TABLE \"webhooks\" (\"id\" bigserial primary key, \"url\" character varying NOT NULL, \"events\" character varying[] DEFAULT '{}' NOT NULL, \"secret\" character varying DEFAULT '' NOT NULL, \"enabled\" boolean DEFAULT TRUE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE UNIQUE INDEX \"index_webhooks_on_url\" ON \"webhooks\" (\"url\")",
    },
    Migration {
        version: 20220611210335,
        sql: "CREATE TABLE \"user_roles\" (\"id\" bigserial primary key, \"name\" character varying DEFAULT '' NOT NULL, \"color\" character varying DEFAULT '' NOT NULL, \"position\" integer DEFAULT 0 NOT NULL, \"permissions\" bigint DEFAULT 0 NOT NULL, \"highlighted\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL)",
    },
    Migration {
        version: 20220611212541,
        sql: "ALTER TABLE \"users\" ADD \"role_id\" bigint; ALTER TABLE \"users\" ADD CONSTRAINT \"fk_rails_642f17018b\"\nFOREIGN KEY (\"role_id\")\n  REFERENCES \"user_roles\" (\"id\")\n ON DELETE SET NULL; CREATE INDEX CONCURRENTLY \"index_users_on_role_id\" ON \"users\" (\"role_id\") WHERE role_id IS NOT NULL",
    },
    Migration {
        version: 20220613110628,
        sql: "CREATE TABLE \"custom_filter_keywords\" (\"id\" bigserial primary key, \"custom_filter_id\" bigint NOT NULL, \"keyword\" text DEFAULT '' NOT NULL, \"whole_word\" boolean DEFAULT TRUE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_5a49a74012\"\nFOREIGN KEY (\"custom_filter_id\")\n  REFERENCES \"custom_filters\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_custom_filter_keywords_on_custom_filter_id\" ON \"custom_filter_keywords\" (\"custom_filter_id\")",
    },
    Migration {
        version: 20220613110711,
        sql: "INSERT INTO custom_filter_keywords (id, custom_filter_id, keyword, whole_word, created_at, updated_at) SELECT id, id, phrase, whole_word, created_at, updated_at FROM custom_filters",
    },
    Migration {
        version: 20220613110834,
        sql: "ALTER TABLE \"custom_filters\" ADD \"action\" integer DEFAULT 0 NOT NULL; UPDATE custom_filters SET action = 1 WHERE irreversible IS TRUE",
    },
    Migration {
        version: 20220710102457,
        sql: "ALTER TABLE \"tags\" ADD \"display_name\" character varying",
    },
    Migration {
        version: 20220714171049,
        sql: "CREATE TABLE \"tag_follows\" (\"id\" bigserial primary key, \"tag_id\" bigint NOT NULL, \"account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_0deefe597f\"\nFOREIGN KEY (\"tag_id\")\n  REFERENCES \"tags\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_091e831473\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_tag_follows_on_tag_id\" ON \"tag_follows\" (\"tag_id\"); CREATE UNIQUE INDEX \"index_tag_follows_on_account_id_and_tag_id\" ON \"tag_follows\" (\"account_id\", \"tag_id\")",
    },
    Migration {
        version: 20220808101323,
        sql: "CREATE TABLE \"custom_filter_statuses\" (\"id\" bigserial primary key, \"custom_filter_id\" bigint NOT NULL, \"status_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_e2ddaf5b14\"\nFOREIGN KEY (\"custom_filter_id\")\n  REFERENCES \"custom_filters\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_2f6d20c0cf\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_custom_filter_statuses_on_custom_filter_id\" ON \"custom_filter_statuses\" (\"custom_filter_id\"); CREATE INDEX \"index_custom_filter_statuses_on_status_id\" ON \"custom_filter_statuses\" (\"status_id\")",
    },
    Migration {
        version: 20220824164433,
        sql: "ALTER TABLE \"admin_action_logs\" ADD \"human_identifier\" character varying, ADD \"route_param\" character varying, ADD \"permalink\" character varying",
    },
    Migration {
        version: 20220824233535,
        sql: "CREATE TABLE \"status_trends\" (\"id\" bigserial primary key, \"status_id\" bigint NOT NULL, \"account_id\" bigint NOT NULL, \"score\" float DEFAULT 0.0 NOT NULL, \"rank\" integer DEFAULT 0 NOT NULL, \"allowed\" boolean DEFAULT FALSE NOT NULL, \"language\" character varying, CONSTRAINT \"fk_rails_68c610dc1a\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a6b527ea49\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_status_trends_on_status_id\" ON \"status_trends\" (\"status_id\"); CREATE INDEX \"index_status_trends_on_account_id\" ON \"status_trends\" (\"account_id\")",
    },
    Migration {
        version: 20220827195229,
        sql: "ALTER TABLE \"canonical_email_blocks\" ALTER COLUMN \"reference_account_id\" TYPE bigint, ALTER COLUMN \"reference_account_id\" DROP DEFAULT, ALTER COLUMN \"reference_account_id\" DROP NOT NULL",
    },
    Migration {
        version: 20220829192633,
        sql: "ALTER TABLE \"follows\" ADD \"languages\" character varying[]",
    },
    Migration {
        version: 20220829192658,
        sql: "ALTER TABLE \"follow_requests\" ADD \"languages\" character varying[]",
    },
    Migration {
        version: 20221006061337,
        sql: "CREATE TABLE \"preview_card_trends\" (\"id\" bigserial primary key, \"preview_card_id\" bigint NOT NULL, \"score\" float DEFAULT 0.0 NOT NULL, \"rank\" integer DEFAULT 0 NOT NULL, \"allowed\" boolean DEFAULT FALSE NOT NULL, \"language\" character varying, CONSTRAINT \"fk_rails_371593db34\"\nFOREIGN KEY (\"preview_card_id\")\n  REFERENCES \"preview_cards\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_preview_card_trends_on_preview_card_id\" ON \"preview_card_trends\" (\"preview_card_id\")",
    },
    Migration {
        version: 20221012181003,
        sql: "ALTER TABLE \"site_uploads\" ADD \"blurhash\" character varying",
    },
    Migration {
        version: 20221021055441,
        sql: "DELETE FROM featured_tags a USING featured_tags b WHERE a.account_id = b.account_id AND a.tag_id = b.tag_id AND a.id > b.id; CREATE UNIQUE INDEX CONCURRENTLY \"index_featured_tags_on_account_id_and_tag_id\" ON \"featured_tags\" (\"account_id\", \"tag_id\"); DROP INDEX CONCURRENTLY IF EXISTS \"index_featured_tags_on_account_id\"",
    },
    Migration {
        version: 20221025171544,
        sql: "DELETE FROM ip_blocks a USING ip_blocks b WHERE a.ip = b.ip AND a.id > b.id; CREATE UNIQUE INDEX CONCURRENTLY \"index_ip_blocks_on_ip\" ON \"ip_blocks\" (\"ip\")",
    },
    Migration {
        version: 20221104133904,
        sql: "ALTER TABLE \"featured_tags\" ADD \"name\" character varying",
    },
    Migration {
        version: 20230129023109,
        sql: "ALTER TABLE \"webhooks\" ADD \"template\" text",
    },
    Migration {
        version: 20230215074327,
        sql: "ALTER TABLE \"users\" ADD \"settings\" text",
    },
    Migration {
        version: 20230215074423,
        sql: "",
    },
    Migration {
        version: 20230330135507,
        sql: "CREATE TABLE \"bulk_imports\" (\"id\" bigserial primary key, \"type\" integer NOT NULL, \"state\" integer NOT NULL, \"total_items\" integer DEFAULT 0 NOT NULL, \"imported_items\" integer DEFAULT 0 NOT NULL, \"processed_items\" integer DEFAULT 0 NOT NULL, \"finished_at\" timestamp, \"overwrite\" boolean DEFAULT FALSE NOT NULL, \"likely_mismatched\" boolean DEFAULT FALSE NOT NULL, \"original_filename\" character varying DEFAULT '' NOT NULL, \"account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_1d89c0f8b2\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_bulk_imports_on_account_id\" ON \"bulk_imports\" (\"account_id\"); CREATE INDEX \"index_bulk_imports_unconfirmed\" ON \"bulk_imports\" (\"id\") WHERE state = 0",
    },
    Migration {
        version: 20230330140036,
        sql: "CREATE TABLE \"bulk_import_rows\" (\"id\" bigserial primary key, \"bulk_import_id\" bigint NOT NULL, \"data\" jsonb, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_d39af34335\"\nFOREIGN KEY (\"bulk_import_id\")\n  REFERENCES \"bulk_imports\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_bulk_import_rows_on_bulk_import_id\" ON \"bulk_import_rows\" (\"bulk_import_id\")",
    },
    Migration {
        version: 20230330155710,
        sql: "ALTER TABLE \"list_accounts\" ADD \"follow_request_id\" bigint; ALTER TABLE \"list_accounts\" ADD CONSTRAINT \"fk_rails_f11f9d1fcc\"\nFOREIGN KEY (\"follow_request_id\")\n  REFERENCES \"follow_requests\" (\"id\")\n ON DELETE CASCADE; CREATE INDEX CONCURRENTLY \"index_list_accounts_on_follow_request_id\" ON \"list_accounts\" (\"follow_request_id\") WHERE follow_request_id IS NOT NULL",
    },
    Migration {
        version: 20230524190515,
        sql: "CREATE INDEX CONCURRENTLY \"index_accounts_on_domain_and_id\" ON \"accounts\" (\"domain\", \"id\")",
    },
    Migration {
        version: 20230524192812,
        sql: "UPDATE accounts SET domain = lower(domain) WHERE domain IS NOT NULL AND domain != lower(domain)",
    },
    Migration {
        version: 20230524194155,
        sql: "CREATE INDEX CONCURRENTLY \"index_instances_on_reverse_domain\" ON \"instances\" (reverse('.' || domain), domain)",
    },
    Migration {
        version: 20230531153942,
        sql: "ALTER TABLE accounts_tags ADD PRIMARY KEY USING INDEX index_accounts_tags_on_tag_id_and_account_id; ALTER INDEX index_accounts_tags_on_tag_id_and_account_id RENAME TO accounts_tags_pkey",
    },
    Migration {
        version: 20230531154811,
        sql: "ALTER TABLE statuses_tags ADD PRIMARY KEY USING INDEX index_statuses_tags_on_tag_id_and_status_id; ALTER INDEX index_statuses_tags_on_tag_id_and_status_id RENAME TO statuses_tags_pkey",
    },
    Migration {
        version: 20230605085710,
        sql: "ALTER TABLE \"lists\" ADD \"exclusive\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20230605085711,
        sql: "ALTER TABLE \"users\" ADD \"time_zone\" character varying",
    },
    Migration {
        version: 20230630145300,
        sql: "CREATE INDEX CONCURRENTLY \"index_backups_on_user_id\" ON \"backups\" (\"user_id\")",
    },
    Migration {
        version: 20230702131023,
        sql: "CREATE INDEX CONCURRENTLY \"index_oauth_applications_on_superapp\" ON \"oauth_applications\" (\"superapp\") WHERE superapp = true",
    },
    Migration {
        version: 20230702151753,
        sql: "CREATE INDEX CONCURRENTLY \"index_users_on_unconfirmed_email\" ON \"users\" (\"unconfirmed_email\") WHERE unconfirmed_email IS NOT NULL",
    },
    Migration {
        version: 20230724160715,
        sql: "ALTER TABLE \"preview_cards\" ADD \"published_at\" timestamp(6)",
    },
    Migration {
        version: 20230725213448,
        sql: "ALTER TABLE \"preview_cards\" ADD \"image_description\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20230814223300,
        sql: "ALTER TABLE \"accounts\" ADD \"indexable\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20230818141056,
        sql: "CREATE MATERIALIZED VIEW \"global_follow_recommendations\" AS\n  SELECT\n  account_id,\n  sum(rank) AS rank,\n  array_agg(reason) AS reason\nFROM (\n  SELECT\n    account_summaries.account_id AS account_id,\n    count(follows.id) / (1.0 + count(follows.id)) AS rank,\n    'most_followed' AS reason\n  FROM follows\n  INNER JOIN account_summaries ON account_summaries.account_id = follows.target_account_id\n  INNER JOIN users ON users.account_id = follows.account_id\n  WHERE users.current_sign_in_at >= (now() - interval '30 days')\n    AND account_summaries.sensitive = 'f'\n    AND NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions WHERE follow_recommendation_suppressions.account_id = follows.target_account_id)\n  GROUP BY account_summaries.account_id\n  HAVING count(follows.id) >= 5\n  UNION ALL\n  SELECT account_summaries.account_id AS account_id,\n         sum(status_stats.reblogs_count + status_stats.favourites_count) / (1.0 + sum(status_stats.reblogs_count + status_stats.favourites_count)) AS rank,\n         'most_interactions' AS reason\n  FROM status_stats\n  INNER JOIN statuses ON statuses.id = status_stats.status_id\n  INNER JOIN account_summaries ON account_summaries.account_id = statuses.account_id\n  WHERE statuses.id >= ((date_part('epoch', now() - interval '30 days') * 1000)::bigint << 16)\n    AND account_summaries.sensitive = 'f'\n    AND NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions WHERE follow_recommendation_suppressions.account_id = statuses.account_id)\n  GROUP BY account_summaries.account_id\n  HAVING sum(status_stats.reblogs_count + status_stats.favourites_count) >= 5\n) t0\nGROUP BY account_id\nORDER BY rank DESC; CREATE UNIQUE INDEX \"index_global_follow_recommendations_on_account_id\" ON \"global_follow_recommendations\" (\"account_id\")",
    },
    Migration {
        version: 20230822081029,
        sql: "CREATE TABLE \"software_updates\" (\"id\" bigserial primary key, \"version\" character varying NOT NULL, \"urgent\" boolean DEFAULT FALSE NOT NULL, \"type\" integer DEFAULT 0 NOT NULL, \"release_notes\" character varying DEFAULT '' NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE UNIQUE INDEX \"index_software_updates_on_version\" ON \"software_updates\" (\"version\")",
    },
    Migration {
        version: 20230907150100,
        sql: "CREATE INDEX CONCURRENTLY \"index_account_stats_on_last_status_at_and_account_id\" ON \"account_stats\" (\"last_status_at\" DESC NULLS LAST, \"account_id\")",
    },
    Migration {
        version: 20231006183200,
        sql: "ALTER TABLE \"preview_cards_statuses\" ADD \"url\" character varying",
    },
    Migration {
        version: 20231018192110,
        sql: "DELETE FROM webauthn_credentials WHERE id NOT IN (SELECT DISTINCT ON (user_id, nickname) id FROM webauthn_credentials ORDER BY user_id, nickname, id ASC); CREATE UNIQUE INDEX CONCURRENTLY \"index_webauthn_credentials_on_user_id_and_nickname\" ON \"webauthn_credentials\" (\"user_id\", \"nickname\")",
    },
    Migration {
        version: 20231018193209,
        sql: "DELETE FROM account_aliases WHERE id NOT IN (SELECT DISTINCT ON (account_id, uri) id FROM account_aliases ORDER BY account_id, uri, id ASC); CREATE UNIQUE INDEX CONCURRENTLY \"index_account_aliases_on_account_id_and_uri\" ON \"account_aliases\" (\"account_id\", \"uri\")",
    },
    Migration {
        version: 20231018193355,
        sql: "DELETE FROM custom_filter_statuses WHERE id NOT IN (SELECT DISTINCT ON (status_id, custom_filter_id) id FROM custom_filter_statuses ORDER BY status_id, custom_filter_id, id ASC); CREATE UNIQUE INDEX CONCURRENTLY \"index_custom_filter_statuses_on_status_id_and_custom_filter_id\" ON \"custom_filter_statuses\" (\"status_id\", \"custom_filter_id\")",
    },
    Migration {
        version: 20231018193659,
        sql: "DELETE FROM identities WHERE id NOT IN (SELECT DISTINCT ON (uid, provider) id FROM identities ORDER BY uid, provider, id ASC); CREATE UNIQUE INDEX CONCURRENTLY \"index_identities_on_uid_and_provider\" ON \"identities\" (\"uid\", \"provider\")",
    },
    Migration {
        version: 20231210154528,
        sql: "ALTER TABLE \"users\" ADD \"otp_secret\" character varying",
    },
    Migration {
        version: 20231211234923,
        sql: "CREATE TABLE \"follow_recommendation_mutes\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"target_account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_d36abd69ea\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_a9f09ec9a8\"\nFOREIGN KEY (\"target_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_follow_recommendation_mutes_on_target_account_id\" ON \"follow_recommendation_mutes\" (\"target_account_id\"); CREATE UNIQUE INDEX \"idx_on_account_id_target_account_id_a8c8ddf44e\" ON \"follow_recommendation_mutes\" (\"account_id\", \"target_account_id\")",
    },
    Migration {
        version: 20231212073317,
        sql: "CREATE INDEX CONCURRENTLY \"idx_on_account_id_language_sensitive_250461e1eb\" ON \"account_summaries\" (\"account_id\", \"language\", \"sensitive\")",
    },
    Migration {
        version: 20231222100226,
        sql: "ALTER TABLE \"email_domain_blocks\" ADD \"allow_with_approval\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20240109103012,
        sql: "UPDATE users SET locale = 'fr-CA' WHERE locale = 'fr-QC'",
    },
    Migration {
        version: 20240111033014,
        sql: "CREATE TABLE \"generated_annual_reports\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"year\" integer NOT NULL, \"data\" jsonb NOT NULL, \"schema_version\" integer NOT NULL, \"viewed_at\" timestamp(6), \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_4ca37f035c\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n); CREATE UNIQUE INDEX \"index_generated_annual_reports_on_account_id_and_year\" ON \"generated_annual_reports\" (\"account_id\", \"year\")",
    },
    Migration {
        version: 20240217171534,
        sql: "ALTER TABLE \"status_pins\" ALTER COLUMN \"created_at\" DROP DEFAULT; ALTER TABLE \"status_pins\" ALTER COLUMN \"updated_at\" DROP DEFAULT",
    },
    Migration {
        version: 20240221195424,
        sql: "ALTER TABLE \"notifications\" ADD \"filtered\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20240221195828,
        sql: "CREATE TABLE \"notification_requests\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"from_account_id\" bigint NOT NULL, \"last_status_id\" bigint NOT NULL, \"notifications_count\" bigint DEFAULT 0 NOT NULL, \"dismissed\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_881c7f71c4\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_5632f121b4\"\nFOREIGN KEY (\"from_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_61c7aa9c1f\"\nFOREIGN KEY (\"last_status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE SET NULL); CREATE INDEX \"index_notification_requests_on_from_account_id\" ON \"notification_requests\" (\"from_account_id\"); CREATE INDEX \"index_notification_requests_on_last_status_id\" ON \"notification_requests\" (\"last_status_id\"); CREATE UNIQUE INDEX \"index_notification_requests_on_account_id_and_from_account_id\" ON \"notification_requests\" (\"account_id\", \"from_account_id\"); CREATE INDEX \"index_notification_requests_on_account_id_and_id\" ON \"notification_requests\" (\"account_id\", \"id\" DESC) WHERE dismissed = false",
    },
    Migration {
        version: 20240221211359,
        sql: "ALTER TABLE notification_requests ALTER COLUMN id SET DEFAULT timestamp_id('notification_requests')",
    },
    Migration {
        version: 20240222193403,
        sql: "CREATE TABLE \"notification_permissions\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"from_account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_7c0bed08df\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n, CONSTRAINT \"fk_rails_e3e0aaad70\"\nFOREIGN KEY (\"from_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n); CREATE INDEX \"index_notification_permissions_on_account_id\" ON \"notification_permissions\" (\"account_id\"); CREATE INDEX \"index_notification_permissions_on_from_account_id\" ON \"notification_permissions\" (\"from_account_id\")",
    },
    Migration {
        version: 20240222203722,
        sql: "CREATE TABLE \"notification_policies\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"filter_not_following\" boolean DEFAULT FALSE NOT NULL, \"filter_not_followers\" boolean DEFAULT FALSE NOT NULL, \"filter_new_accounts\" boolean DEFAULT FALSE NOT NULL, \"filter_private_mentions\" boolean DEFAULT TRUE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_506d62f0da\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n); CREATE UNIQUE INDEX \"index_notification_policies_on_account_id\" ON \"notification_policies\" (\"account_id\")",
    },
    Migration {
        version: 20240227191620,
        sql: "CREATE INDEX CONCURRENTLY \"index_notifications_on_filtered\" ON \"notifications\" (\"account_id\", \"id\" DESC, \"type\") WHERE filtered = false",
    },
    Migration {
        version: 20240304090449,
        sql: "INSERT INTO notification_policies (account_id, filter_not_followers, filter_not_following, filter_private_mentions, created_at, updated_at) SELECT account_id, COALESCE((settings::jsonb ->> 'interactions.must_be_follower')::boolean, false), COALESCE((settings::jsonb ->> 'interactions.must_be_following')::boolean, false), COALESCE((settings::jsonb ->> 'interactions.must_be_following_dm')::boolean, false), CURRENT_TIMESTAMP, CURRENT_TIMESTAMP FROM users WHERE settings IS NOT NULL AND (COALESCE((settings::jsonb ->> 'interactions.must_be_follower')::boolean, false) OR COALESCE((settings::jsonb ->> 'interactions.must_be_following')::boolean, false) OR NOT COALESCE((settings::jsonb ->> 'interactions.must_be_following_dm')::boolean, false)) ON CONFLICT (account_id) DO UPDATE SET filter_not_followers = EXCLUDED.filter_not_followers, filter_not_following = EXCLUDED.filter_not_following, filter_private_mentions = EXCLUDED.filter_private_mentions, updated_at = EXCLUDED.updated_at",
    },
    Migration {
        version: 20240310123453,
        sql: "ALTER TABLE \"rules\" ADD \"hint\" text DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20240312100644,
        sql: "CREATE TABLE \"relationship_severance_events\" (\"id\" bigserial primary key, \"type\" integer NOT NULL, \"target_name\" character varying NOT NULL, \"purged\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE INDEX \"index_relationship_severance_events_on_type_and_target_name\" ON \"relationship_severance_events\" (\"type\", \"target_name\")",
    },
    Migration {
        version: 20240312105620,
        sql: "CREATE TABLE \"severed_relationships\" (\"id\" bigserial primary key, \"relationship_severance_event_id\" bigint NOT NULL, \"local_account_id\" bigint NOT NULL, \"remote_account_id\" bigint NOT NULL, \"direction\" integer NOT NULL, \"show_reblogs\" boolean, \"notify\" boolean, \"languages\" character varying[], \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_5054494e1e\"\nFOREIGN KEY (\"relationship_severance_event_id\")\n  REFERENCES \"relationship_severance_events\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_98ff099d4c\"\nFOREIGN KEY (\"local_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_f7afd97ba4\"\nFOREIGN KEY (\"remote_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_severed_relationships_on_remote_account_id\" ON \"severed_relationships\" (\"remote_account_id\"); CREATE UNIQUE INDEX \"index_severed_relationships_on_unique_tuples\" ON \"severed_relationships\" (\"relationship_severance_event_id\", \"local_account_id\", \"direction\", \"remote_account_id\"); CREATE INDEX \"index_severed_relationships_on_local_account_and_event\" ON \"severed_relationships\" (\"local_account_id\", \"relationship_severance_event_id\")",
    },
    Migration {
        version: 20240320140159,
        sql: "CREATE TABLE \"account_relationship_severance_events\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"relationship_severance_event_id\" bigint NOT NULL, \"relationships_count\" integer DEFAULT 0 NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_030c916965\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_8a34c3a361\"\nFOREIGN KEY (\"relationship_severance_event_id\")\n  REFERENCES \"relationship_severance_events\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_account_relationship_severance_events_on_account_id\" ON \"account_relationship_severance_events\" (\"account_id\"); CREATE INDEX \"idx_on_relationship_severance_event_id_403f53e707\" ON \"account_relationship_severance_events\" (\"relationship_severance_event_id\"); CREATE UNIQUE INDEX \"idx_on_account_id_relationship_severance_event_id_7bd82bf20e\" ON \"account_relationship_severance_events\" (\"account_id\", \"relationship_severance_event_id\")",
    },
    Migration {
        version: 20240320163441,
        sql: "ALTER TABLE \"notification_requests\" ALTER COLUMN \"last_status_id\" DROP NOT NULL",
    },
    Migration {
        version: 20240322125607,
        sql: "ALTER TABLE \"account_relationship_severance_events\" ADD \"followers_count\" integer DEFAULT 0 NOT NULL; ALTER TABLE \"account_relationship_severance_events\" ADD \"following_count\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20240510192043,
        sql: "ALTER TABLE notification_policies DROP CONSTRAINT fk_rails_506d62f0da, ADD CONSTRAINT fk_rails_506d62f0da FOREIGN KEY (account_id) REFERENCES accounts(id) ON DELETE CASCADE",
    },
    Migration {
        version: 20240513095755,
        sql: "ALTER TABLE \"notifications\" ADD \"group_key\" character varying",
    },
    Migration {
        version: 20240513123807,
        sql: "CREATE INDEX CONCURRENTLY \"index_notifications_on_account_id_and_group_key\" ON \"notifications\" (\"account_id\", \"group_key\") WHERE group_key IS NOT NULL",
    },
    Migration {
        version: 20240522041528,
        sql: "ALTER TABLE \"preview_cards\" ADD \"author_account_id\" bigint; ALTER TABLE \"preview_cards\" ADD CONSTRAINT \"fk_rails_dca4905b94\"\nFOREIGN KEY (\"author_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL; CREATE INDEX CONCURRENTLY \"index_preview_cards_on_author_account_id\" ON \"preview_cards\" (\"author_account_id\") WHERE author_account_id IS NOT NULL",
    },
    Migration {
        version: 20240607093446,
        sql: "ALTER TABLE \"mentions\" ADD CONSTRAINT mentions_status_id_null CHECK (status_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20240607093954,
        sql: "ALTER TABLE \"mentions\" VALIDATE CONSTRAINT \"mentions_status_id_null\"; ALTER TABLE \"mentions\" ALTER COLUMN \"status_id\" SET NOT NULL; ALTER TABLE \"mentions\" DROP CONSTRAINT \"mentions_status_id_null\"",
    },
    Migration {
        version: 20240607094603,
        sql: "ALTER TABLE \"mentions\" ADD CONSTRAINT mentions_account_id_null CHECK (account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20240607094856,
        sql: "ALTER TABLE \"mentions\" VALIDATE CONSTRAINT \"mentions_account_id_null\"; ALTER TABLE \"mentions\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"mentions\" DROP CONSTRAINT \"mentions_account_id_null\"",
    },
    Migration {
        version: 20240713171841,
        sql: "ALTER TABLE \"reports\" ADD \"application_id\" bigint; ALTER TABLE \"reports\" ADD CONSTRAINT \"fk_rails_3deb8c7acb\"\nFOREIGN KEY (\"application_id\")\n  REFERENCES \"oauth_applications\" (\"id\")\n ON DELETE SET NULL NOT VALID",
    },
    Migration {
        version: 20240713171909,
        sql: "ALTER TABLE \"reports\" VALIDATE CONSTRAINT \"fk_rails_3deb8c7acb\"",
    },
    Migration {
        version: 20240724181224,
        sql: "ALTER TABLE \"oauth_access_grants\" ADD \"code_challenge\" character varying; ALTER TABLE \"oauth_access_grants\" ADD \"code_challenge_method\" character varying",
    },
    Migration {
        version: 20240808114841,
        sql: "ALTER TABLE \"notification_policies\" ADD \"for_not_following\" integer DEFAULT 0 NOT NULL; ALTER TABLE \"notification_policies\" ADD \"for_not_followers\" integer DEFAULT 0 NOT NULL; ALTER TABLE \"notification_policies\" ADD \"for_new_accounts\" integer DEFAULT 0 NOT NULL; ALTER TABLE \"notification_policies\" ADD \"for_private_mentions\" integer DEFAULT 1 NOT NULL; ALTER TABLE \"notification_policies\" ADD \"for_limited_accounts\" integer DEFAULT 1 NOT NULL",
    },
    Migration {
        version: 20240808124338,
        sql: "UPDATE notification_policies SET for_not_following = CASE filter_not_following WHEN true THEN 1 ELSE 0 END, for_not_followers = CASE filter_not_followers WHEN true THEN 1 ELSE 0 END, for_new_accounts = CASE filter_new_accounts WHEN true THEN 1 ELSE 0 END, for_private_mentions = CASE filter_private_mentions WHEN true THEN 1 ELSE 0 END",
    },
    Migration {
        version: 20240909014637,
        sql: "ALTER TABLE \"accounts\" ADD \"attribution_domains\" character varying[] DEFAULT '{}'",
    },
    Migration {
        version: 20240918233930,
        sql: "ALTER TABLE \"statuses\" ADD \"fetched_replies_at\" timestamp(6)",
    },
    Migration {
        version: 20241007071624,
        sql: "ALTER TABLE notification_permissions DROP CONSTRAINT fk_rails_7c0bed08df, ADD CONSTRAINT fk_rails_7c0bed08df FOREIGN KEY (account_id) REFERENCES accounts(id) ON DELETE CASCADE, DROP CONSTRAINT fk_rails_e3e0aaad70, ADD CONSTRAINT fk_rails_e3e0aaad70 FOREIGN KEY (from_account_id) REFERENCES accounts(id) ON DELETE CASCADE",
    },
    Migration {
        version: 20241014010506,
        sql: "DROP INDEX  IF EXISTS \"index_account_aliases_on_account_id\"; DROP INDEX  IF EXISTS \"index_account_relationship_severance_events_on_account_id\"; DROP INDEX  IF EXISTS \"index_custom_filter_statuses_on_status_id\"; DROP INDEX  IF EXISTS \"index_webauthn_credentials_on_user_id\"",
    },
    Migration {
        version: 20241022214312,
        sql: "ALTER TABLE \"status_stats\" ADD \"untrusted_favourites_count\" bigint; ALTER TABLE \"status_stats\" ADD \"untrusted_reblogs_count\" bigint",
    },
    Migration {
        version: 20241104082851,
        sql: "CREATE TABLE \"annual_report_statuses_per_account_counts\" (\"id\" bigserial primary key, \"year\" integer NOT NULL, \"account_id\" bigint NOT NULL, \"statuses_count\" bigint NOT NULL); CREATE UNIQUE INDEX \"idx_on_year_account_id_ff3e167cef\" ON \"annual_report_statuses_per_account_counts\" (\"year\", \"account_id\")",
    },
    Migration {
        version: 20241111141355,
        sql: "CREATE TABLE \"tag_trends\" (\"id\" bigserial primary key, \"tag_id\" bigint NOT NULL, \"score\" float DEFAULT 0.0 NOT NULL, \"rank\" integer DEFAULT 0 NOT NULL, \"allowed\" boolean DEFAULT FALSE NOT NULL, \"language\" character varying DEFAULT '' NOT NULL, CONSTRAINT \"fk_rails_3033046460\"\nFOREIGN KEY (\"tag_id\")\n  REFERENCES \"tags\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_tag_trends_on_tag_id_and_language\" ON \"tag_trends\" (\"tag_id\", \"language\")",
    },
    Migration {
        version: 20241123224956,
        sql: "CREATE TABLE \"terms_of_services\" (\"id\" bigserial primary key, \"text\" text DEFAULT '' NOT NULL, \"changelog\" text DEFAULT '' NOT NULL, \"published_at\" timestamp(6), \"notification_sent_at\" timestamp(6), \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL)",
    },
    Migration {
        version: 20241205103523,
        sql: "CREATE TABLE \"fasp_providers\" (\"id\" bigserial primary key, \"confirmed\" boolean DEFAULT FALSE NOT NULL, \"name\" character varying NOT NULL, \"base_url\" character varying NOT NULL, \"sign_in_url\" character varying, \"remote_identifier\" character varying NOT NULL, \"provider_public_key_pem\" character varying NOT NULL, \"server_private_key_pem\" character varying NOT NULL, \"capabilities\" jsonb DEFAULT '[]' NOT NULL, \"privacy_policy\" jsonb, \"contact_email\" character varying, \"fediverse_account\" character varying, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE UNIQUE INDEX \"index_fasp_providers_on_base_url\" ON \"fasp_providers\" (\"base_url\")",
    },
    Migration {
        version: 20241205135901,
        sql: "DELETE FROM settings WHERE thing_type IS NOT NULL AND thing_id IS NOT NULL; DELETE FROM settings WHERE var IN ('notification_emails', 'interactions', 'boost_modal', 'auto_play_gif', 'delete_modal', 'system_font_ui', 'default_sensitive', 'unfollow_modal', 'reduce_motion', 'display_sensitive_media', 'hide_network', 'expand_spoilers', 'display_media', 'aggregate_reblogs', 'show_application', 'advanced_layout', 'use_blurhash', 'use_pending_items')",
    },
    Migration {
        version: 20241205162640,
        sql: "ALTER TABLE webauthn_credentials DROP CONSTRAINT fk_rails_a4355aef77, ADD CONSTRAINT fk_rails_a4355aef77 FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE",
    },
    Migration {
        version: 20241205163118,
        sql: "ALTER TABLE account_moderation_notes DROP CONSTRAINT fk_rails_3f8b75089b, ADD CONSTRAINT fk_rails_3f8b75089b FOREIGN KEY (account_id) REFERENCES accounts(id) ON DELETE CASCADE; ALTER TABLE account_moderation_notes DROP CONSTRAINT fk_rails_dd62ed5ac3, ADD CONSTRAINT fk_rails_dd62ed5ac3 FOREIGN KEY (target_account_id) REFERENCES accounts(id) ON DELETE CASCADE",
    },
    Migration {
        version: 20241206131513,
        sql: "CREATE TABLE \"fasp_debug_callbacks\" (\"id\" bigserial primary key, \"fasp_provider_id\" bigint NOT NULL, \"ip\" character varying NOT NULL, \"request_body\" text NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_c1650087cd\"\nFOREIGN KEY (\"fasp_provider_id\")\n  REFERENCES \"fasp_providers\" (\"id\")\n); CREATE INDEX \"index_fasp_debug_callbacks_on_fasp_provider_id\" ON \"fasp_debug_callbacks\" (\"fasp_provider_id\")",
    },
    Migration {
        version: 20241210140838,
        sql: "DELETE FROM account_pins WHERE account_id IS NULL OR target_account_id IS NULL; ALTER TABLE \"account_pins\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"account_pins\" ALTER COLUMN \"target_account_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212152158,
        sql: "DELETE FROM account_aliases WHERE account_id IS NULL; ALTER TABLE \"account_aliases\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212152618,
        sql: "DELETE FROM account_deletion_requests WHERE account_id IS NULL; ALTER TABLE \"account_deletion_requests\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212152734,
        sql: "DELETE FROM account_domain_blocks WHERE account_id IS NULL OR domain IS NULL; ALTER TABLE \"account_domain_blocks\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"account_domain_blocks\" ALTER COLUMN \"domain\" SET NOT NULL",
    },
    Migration {
        version: 20241212152910,
        sql: "DELETE FROM admin_action_logs WHERE account_id IS NULL; ALTER TABLE \"admin_action_logs\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212153054,
        sql: "DELETE FROM announcement_mutes WHERE account_id IS NULL OR announcement_id IS NULL; ALTER TABLE \"announcement_mutes\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"announcement_mutes\" ALTER COLUMN \"announcement_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212153202,
        sql: "DELETE FROM announcement_reactions WHERE account_id IS NULL OR announcement_id IS NULL; ALTER TABLE \"announcement_reactions\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"announcement_reactions\" ALTER COLUMN \"announcement_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212153254,
        sql: "DELETE FROM custom_filters WHERE account_id IS NULL; ALTER TABLE \"custom_filters\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212154231,
        sql: "DELETE FROM scheduled_statuses WHERE account_id IS NULL; ALTER TABLE \"scheduled_statuses\" ALTER COLUMN \"account_id\" SET NOT NULL",
    },
    Migration {
        version: 20241212154346,
        sql: "DELETE FROM user_invite_requests WHERE user_id IS NULL; ALTER TABLE \"user_invite_requests\" ALTER COLUMN \"user_id\" SET NOT NULL",
    },
    Migration {
        version: 20241213130230,
        sql: "CREATE TABLE \"fasp_subscriptions\" (\"id\" bigserial primary key, \"category\" character varying NOT NULL, \"subscription_type\" character varying NOT NULL, \"max_batch_size\" integer NOT NULL, \"threshold_timeframe\" integer, \"threshold_shares\" integer, \"threshold_likes\" integer, \"threshold_replies\" integer, \"fasp_provider_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_4c021f5938\"\nFOREIGN KEY (\"fasp_provider_id\")\n  REFERENCES \"fasp_providers\" (\"id\")\n); CREATE INDEX \"index_fasp_subscriptions_on_fasp_provider_id\" ON \"fasp_subscriptions\" (\"fasp_provider_id\")",
    },
    Migration {
        version: 20241213170027,
        sql: "ALTER TABLE \"account_conversations\" ADD CONSTRAINT account_conversations_account_id_null CHECK (account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241213170036,
        sql: "DELETE FROM account_conversations WHERE account_id IS NULL; ALTER TABLE \"account_conversations\" VALIDATE CONSTRAINT \"account_conversations_account_id_null\"; ALTER TABLE \"account_conversations\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"account_conversations\" DROP CONSTRAINT \"account_conversations_account_id_null\"",
    },
    Migration {
        version: 20241213170043,
        sql: "ALTER TABLE \"account_conversations\" ADD CONSTRAINT account_conversations_conversation_id_null CHECK (conversation_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241213170053,
        sql: "DELETE FROM account_conversations WHERE conversation_id IS NULL; ALTER TABLE \"account_conversations\" VALIDATE CONSTRAINT \"account_conversations_conversation_id_null\"; ALTER TABLE \"account_conversations\" ALTER COLUMN \"conversation_id\" SET NOT NULL; ALTER TABLE \"account_conversations\" DROP CONSTRAINT \"account_conversations_conversation_id_null\"",
    },
    Migration {
        version: 20241216223425,
        sql: "ALTER TABLE \"account_notes\" ADD CONSTRAINT account_notes_account_id_null CHECK (account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216223433,
        sql: "DELETE FROM account_notes WHERE account_id IS NULL; ALTER TABLE \"account_notes\" VALIDATE CONSTRAINT \"account_notes_account_id_null\"; ALTER TABLE \"account_notes\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"account_notes\" DROP CONSTRAINT \"account_notes_account_id_null\"",
    },
    Migration {
        version: 20241216223446,
        sql: "ALTER TABLE \"account_notes\" ADD CONSTRAINT account_notes_target_account_id_null CHECK (target_account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216223452,
        sql: "DELETE FROM account_notes WHERE target_account_id IS NULL; ALTER TABLE \"account_notes\" VALIDATE CONSTRAINT \"account_notes_target_account_id_null\"; ALTER TABLE \"account_notes\" ALTER COLUMN \"target_account_id\" SET NOT NULL; ALTER TABLE \"account_notes\" DROP CONSTRAINT \"account_notes_target_account_id_null\"",
    },
    Migration {
        version: 20241216223852,
        sql: "ALTER TABLE \"markers\" ADD CONSTRAINT markers_user_id_null CHECK (user_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216223859,
        sql: "DELETE FROM markers WHERE user_id IS NULL; ALTER TABLE \"markers\" VALIDATE CONSTRAINT \"markers_user_id_null\"; ALTER TABLE \"markers\" ALTER COLUMN \"user_id\" SET NOT NULL; ALTER TABLE \"markers\" DROP CONSTRAINT \"markers_user_id_null\"",
    },
    Migration {
        version: 20241216224211,
        sql: "ALTER TABLE \"poll_votes\" ADD CONSTRAINT poll_votes_account_id_null CHECK (account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216224218,
        sql: "DELETE FROM poll_votes WHERE account_id IS NULL; ALTER TABLE \"poll_votes\" VALIDATE CONSTRAINT \"poll_votes_account_id_null\"; ALTER TABLE \"poll_votes\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"poll_votes\" DROP CONSTRAINT \"poll_votes_account_id_null\"",
    },
    Migration {
        version: 20241216224229,
        sql: "ALTER TABLE \"poll_votes\" ADD CONSTRAINT poll_votes_poll_id_null CHECK (poll_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216224237,
        sql: "DELETE FROM poll_votes WHERE poll_id IS NULL; ALTER TABLE \"poll_votes\" VALIDATE CONSTRAINT \"poll_votes_poll_id_null\"; ALTER TABLE \"poll_votes\" ALTER COLUMN \"poll_id\" SET NOT NULL; ALTER TABLE \"poll_votes\" DROP CONSTRAINT \"poll_votes_poll_id_null\"",
    },
    Migration {
        version: 20241216224507,
        sql: "ALTER TABLE \"polls\" ADD CONSTRAINT polls_account_id_null CHECK (account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216224514,
        sql: "DELETE FROM polls WHERE account_id IS NULL; ALTER TABLE \"polls\" VALIDATE CONSTRAINT \"polls_account_id_null\"; ALTER TABLE \"polls\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"polls\" DROP CONSTRAINT \"polls_account_id_null\"",
    },
    Migration {
        version: 20241216224520,
        sql: "ALTER TABLE \"polls\" ADD CONSTRAINT polls_status_id_null CHECK (status_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216224530,
        sql: "DELETE FROM polls WHERE status_id IS NULL; ALTER TABLE \"polls\" VALIDATE CONSTRAINT \"polls_status_id_null\"; ALTER TABLE \"polls\" ALTER COLUMN \"status_id\" SET NOT NULL; ALTER TABLE \"polls\" DROP CONSTRAINT \"polls_status_id_null\"",
    },
    Migration {
        version: 20241216224813,
        sql: "ALTER TABLE \"tombstones\" ADD CONSTRAINT tombstones_account_id_null CHECK (account_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20241216224825,
        sql: "DELETE FROM tombstones WHERE account_id IS NULL; ALTER TABLE \"tombstones\" VALIDATE CONSTRAINT \"tombstones_account_id_null\"; ALTER TABLE \"tombstones\" ALTER COLUMN \"account_id\" SET NOT NULL; ALTER TABLE \"tombstones\" DROP CONSTRAINT \"tombstones_account_id_null\"",
    },
    Migration {
        version: 20250103131909,
        sql: "CREATE TABLE \"fasp_backfill_requests\" (\"id\" bigserial primary key, \"category\" character varying NOT NULL, \"max_count\" integer DEFAULT 100 NOT NULL, \"cursor\" character varying, \"fulfilled\" boolean DEFAULT FALSE NOT NULL, \"fasp_provider_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_760d761775\"\nFOREIGN KEY (\"fasp_provider_id\")\n  REFERENCES \"fasp_providers\" (\"id\")\n); CREATE INDEX \"index_fasp_backfill_requests_on_fasp_provider_id\" ON \"fasp_backfill_requests\" (\"fasp_provider_id\")",
    },
    Migration {
        version: 20250108111200,
        sql: "ALTER TABLE \"web_push_subscriptions\" ADD \"standard\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20250221143646,
        sql: "ALTER TABLE \"announcements\" ADD \"notification_sent_at\" timestamp(6)",
    },
    Migration {
        version: 20250224144617,
        sql: "ALTER TABLE \"terms_of_services\" ADD \"effective_date\" date",
    },
    Migration {
        version: 20250305074104,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_terms_of_services_on_effective_date\" ON \"terms_of_services\" (\"effective_date\") WHERE effective_date IS NOT NULL",
    },
    Migration {
        version: 20250313123400,
        sql: "ALTER TABLE \"users\" ADD \"age_verified_at\" timestamp(6)",
    },
    Migration {
        version: 20250328153843,
        sql: "CREATE TABLE \"instance_moderation_notes\" (\"id\" bigserial primary key, \"domain\" character varying NOT NULL, \"account_id\" bigint NOT NULL, \"content\" text, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_62f919e09b\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_instance_moderation_notes_on_domain\" ON \"instance_moderation_notes\" (\"domain\")",
    },
    Migration {
        version: 20250410144908,
        sql: "DROP TABLE \"imports\"",
    },
    Migration {
        version: 20250411094808,
        sql: "CREATE TABLE \"quotes\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"status_id\" bigint NOT NULL, \"quoted_status_id\" bigint, \"quoted_account_id\" bigint, \"state\" integer DEFAULT 0 NOT NULL, \"approval_uri\" character varying, \"activity_uri\" character varying, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_36d54169fc\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_bd3ab4462c\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_38068caa0e\"\nFOREIGN KEY (\"quoted_status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE SET NULL, CONSTRAINT \"fk_rails_bfc5276b70\"\nFOREIGN KEY (\"quoted_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL); CREATE UNIQUE INDEX \"index_quotes_on_status_id\" ON \"quotes\" (\"status_id\"); CREATE INDEX \"index_quotes_on_quoted_status_id\" ON \"quotes\" (\"quoted_status_id\"); CREATE INDEX \"index_quotes_on_quoted_account_id\" ON \"quotes\" (\"quoted_account_id\"); CREATE INDEX \"index_quotes_on_approval_uri\" ON \"quotes\" (\"approval_uri\") WHERE approval_uri IS NOT NULL; CREATE UNIQUE INDEX \"index_quotes_on_activity_uri\" ON \"quotes\" (\"activity_uri\") WHERE activity_uri IS NOT NULL; CREATE INDEX \"index_quotes_on_account_id_and_quoted_account_id\" ON \"quotes\" (\"account_id\", \"quoted_account_id\")",
    },
    Migration {
        version: 20250411095859,
        sql: "ALTER TABLE \"status_edits\" ADD \"quote_id\" bigint",
    },
    Migration {
        version: 20250422083912,
        sql: "ALTER TABLE \"web_push_subscriptions\" ADD CONSTRAINT web_push_subscriptions_user_id_null CHECK (user_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20250422084214,
        sql: "DELETE FROM web_push_subscriptions WHERE user_id IS NULL; ALTER TABLE \"web_push_subscriptions\" VALIDATE CONSTRAINT \"web_push_subscriptions_user_id_null\"; ALTER TABLE \"web_push_subscriptions\" ALTER COLUMN \"user_id\" SET NOT NULL; ALTER TABLE \"web_push_subscriptions\" DROP CONSTRAINT \"web_push_subscriptions_user_id_null\"",
    },
    Migration {
        version: 20250422085027,
        sql: "ALTER TABLE \"web_push_subscriptions\" ADD CONSTRAINT web_push_subscriptions_access_token_id_null CHECK (access_token_id IS NOT NULL) NOT VALID",
    },
    Migration {
        version: 20250422085303,
        sql: "DELETE FROM web_push_subscriptions WHERE access_token_id IS NULL; ALTER TABLE \"web_push_subscriptions\" VALIDATE CONSTRAINT \"web_push_subscriptions_access_token_id_null\"; ALTER TABLE \"web_push_subscriptions\" ALTER COLUMN \"access_token_id\" SET NOT NULL; ALTER TABLE \"web_push_subscriptions\" DROP CONSTRAINT \"web_push_subscriptions_access_token_id_null\"",
    },
    Migration {
        version: 20250425134308,
        sql: "ALTER TABLE quotes ALTER COLUMN id SET DEFAULT timestamp_id('quotes'); DO $$\n  BEGIN\n    CREATE SEQUENCE \"statuses_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"media_attachments_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"accounts_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"notification_requests_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"quotes_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql",
    },
    Migration {
        version: 20250428095029,
        sql: "ALTER TABLE \"statuses\" ADD \"quote_approval_policy\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20250428104538,
        sql: "ALTER TABLE \"users\" ADD \"require_tos_interstitial\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20250520204643,
        sql: "CREATE TABLE \"rule_translations\" (\"id\" bigserial primary key, \"text\" text DEFAULT '' NOT NULL, \"hint\" text DEFAULT '' NOT NULL, \"language\" character varying NOT NULL, \"rule_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_d5fd439dde\"\nFOREIGN KEY (\"rule_id\")\n  REFERENCES \"rules\" (\"id\")\n ON DELETE CASCADE); CREATE UNIQUE INDEX \"index_rule_translations_on_rule_id_and_language\" ON \"rule_translations\" (\"rule_id\", \"language\")",
    },
    Migration {
        version: 20250605110215,
        sql: "ALTER TABLE \"quotes\" ADD \"legacy\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20250627132728,
        sql: "CREATE TABLE \"fasp_follow_recommendations\" (\"id\" bigserial primary key, \"requesting_account_id\" bigint NOT NULL, \"recommended_account_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_71623d7e2c\"\nFOREIGN KEY (\"requesting_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n, CONSTRAINT \"fk_rails_5c63a5fd1b\"\nFOREIGN KEY (\"recommended_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n); CREATE INDEX \"index_fasp_follow_recommendations_on_requesting_account_id\" ON \"fasp_follow_recommendations\" (\"requesting_account_id\"); CREATE INDEX \"index_fasp_follow_recommendations_on_recommended_account_id\" ON \"fasp_follow_recommendations\" (\"recommended_account_id\")",
    },
    Migration {
        version: 20250717003848,
        sql: "CREATE TABLE \"username_blocks\" (\"id\" bigserial primary key, \"username\" character varying NOT NULL, \"normalized_username\" character varying NOT NULL, \"exact\" boolean DEFAULT FALSE NOT NULL, \"allow_with_approval\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE UNIQUE INDEX \"index_username_blocks_on_username_lower_btree\" ON \"username_blocks\" (lower(username)); CREATE INDEX \"index_username_blocks_on_normalized_username\" ON \"username_blocks\" (\"normalized_username\"); INSERT INTO username_blocks (username, normalized_username, exact, allow_with_approval, created_at, updated_at) VALUES ('abuse','abuse',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('account','account',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('accounts','accounts',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('admin','admin',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('administration','administration',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('administrator','administrator',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('admins','admins',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('help','help',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('helpdesk','helpdesk',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('instance','instance',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('mod','mod',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('moderator','moderator',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('moderators','moderators',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('mods','mods',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('owner','owner',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('root','root',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('security','security',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('server','server',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('staff','staff',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('support','support',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('webmaster','webmaster',true,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('mastodon','mastodon',false,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP),('mastadon','mastadon',false,false,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP) ON CONFLICT (lower(username)) DO NOTHING",
    },
    Migration {
        version: 20250805075010,
        sql: "ALTER TABLE \"fasp_providers\" ADD \"delivery_last_failed_at\" timestamp(6)",
    },
    Migration {
        version: 20250819100545,
        sql: "CREATE INDEX CONCURRENTLY \"index_quotes_on_account_id_and_quoted_account_id_and_id\" ON \"quotes\" (\"account_id\", \"quoted_account_id\", \"id\"); DROP INDEX  IF EXISTS \"index_quotes_on_account_id_and_quoted_account_id\"; CREATE INDEX CONCURRENTLY \"index_quotes_on_quoted_status_id_and_id\" ON \"quotes\" (\"quoted_status_id\", \"id\"); DROP INDEX  IF EXISTS \"index_quotes_on_quoted_status_id\"",
    },
    Migration {
        version: 20250820084312,
        sql: "ALTER TABLE \"status_stats\" ADD \"quotes_count\" bigint DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20250828222741,
        sql: "ALTER TABLE \"conversations\" ADD \"parent_status_id\" bigint DEFAULT NULL; ALTER TABLE \"conversations\" ADD \"parent_account_id\" bigint DEFAULT NULL",
    },
    Migration {
        version: 20250902221600,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_conversation_id\" ON \"statuses\" (\"conversation_id\")",
    },
    Migration {
        version: 20250909100506,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_conversations_on_parent_status_id\" ON \"conversations\" (\"parent_status_id\") WHERE parent_status_id IS NOT NULL",
    },
    Migration {
        version: 20250911163952,
        sql: "",
    },
    Migration {
        version: 20250912082651,
        sql: "ALTER TABLE \"accounts\" ADD \"following_url\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20250924170259,
        sql: "ALTER TABLE \"accounts\" ADD \"id_scheme\" integer DEFAULT 0",
    },
    Migration {
        version: 20251002140103,
        sql: "",
    },
    Migration {
        version: 20251007100627,
        sql: "CREATE INDEX CONCURRENTLY \"index_follows_on_target_account_id_and_account_id\" ON \"follows\" (\"target_account_id\", \"account_id\")",
    },
    Migration {
        version: 20251007100813,
        sql: "DROP INDEX CONCURRENTLY IF EXISTS \"index_follows_on_target_account_id\"",
    },
    Migration {
        version: 20251007142305,
        sql: "ALTER TABLE \"accounts\" ALTER COLUMN \"id_scheme\" SET DEFAULT 1",
    },
    Migration {
        version: 20251023210145,
        sql: "",
    },
    Migration {
        version: 20251117023614,
        sql: "ALTER TABLE \"media_attachments\" ADD \"thumbnail_storage_schema_version\" integer",
    },
    Migration {
        version: 20251118115657,
        sql: "CREATE TABLE \"collections\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"name\" character varying NOT NULL, \"description\" text NOT NULL, \"uri\" character varying, \"local\" boolean NOT NULL, \"sensitive\" boolean NOT NULL, \"discoverable\" boolean NOT NULL, \"tag_id\" bigint, \"original_number_of_items\" integer, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_544f142936\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n, CONSTRAINT \"fk_rails_70f13aad15\"\nFOREIGN KEY (\"tag_id\")\n  REFERENCES \"tags\" (\"id\")\n); CREATE INDEX \"index_collections_on_account_id\" ON \"collections\" (\"account_id\"); CREATE INDEX \"index_collections_on_tag_id\" ON \"collections\" (\"tag_id\")",
    },
    Migration {
        version: 20251119093332,
        sql: "CREATE TABLE \"collection_items\" (\"id\" bigserial primary key, \"collection_id\" bigint NOT NULL, \"account_id\" bigint, \"position\" integer DEFAULT 1 NOT NULL, \"object_uri\" character varying, \"approval_uri\" character varying, \"activity_uri\" character varying, \"approval_last_verified_at\" timestamp(6), \"state\" integer DEFAULT 0 NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_b1a778644b\"\nFOREIGN KEY (\"collection_id\")\n  REFERENCES \"collections\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_2eb992658d\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n); CREATE INDEX \"index_collection_items_on_collection_id\" ON \"collection_items\" (\"collection_id\"); CREATE INDEX \"index_collection_items_on_account_id\" ON \"collection_items\" (\"account_id\"); CREATE UNIQUE INDEX \"index_collection_items_on_object_uri\" ON \"collection_items\" (\"object_uri\") WHERE activity_uri IS NOT NULL; CREATE UNIQUE INDEX \"index_collection_items_on_approval_uri\" ON \"collection_items\" (\"approval_uri\") WHERE approval_uri IS NOT NULL",
    },
    Migration {
        version: 20251201154910,
        sql: "ALTER TABLE \"custom_emoji_categories\" ADD \"featured_emoji_id\" bigint; ALTER TABLE \"custom_emoji_categories\" ADD CONSTRAINT \"fk_rails_ad7840c8cf\"\nFOREIGN KEY (\"featured_emoji_id\")\n  REFERENCES \"custom_emojis\" (\"id\")\n ON DELETE SET NULL NOT VALID",
    },
    Migration {
        version: 20251201155054,
        sql: "ALTER TABLE \"custom_emoji_categories\" VALIDATE CONSTRAINT \"fk_rails_ad7840c8cf\"",
    },
    Migration {
        version: 20251202140424,
        sql: "ALTER TABLE \"generated_annual_reports\" ADD \"share_key\" character varying",
    },
    Migration {
        version: 20251209093813,
        sql: "ALTER TABLE \"collections\" ADD \"item_count\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20251217091936,
        sql: "ALTER TABLE \"accounts\" ADD \"feature_approval_policy\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20260115153219,
        sql: "ALTER TABLE collections ALTER COLUMN id SET DEFAULT timestamp_id('collections'); ALTER TABLE collection_items ALTER COLUMN id SET DEFAULT timestamp_id('collection_items'); DO $$\n  BEGIN\n    CREATE SEQUENCE \"statuses_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"media_attachments_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"accounts_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"notification_requests_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"quotes_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"collections_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql; DO $$\n  BEGIN\n    CREATE SEQUENCE \"collection_items_id_seq\";\n  EXCEPTION WHEN duplicate_table THEN\n\n  END\n$$ LANGUAGE plpgsql",
    },
    Migration {
        version: 20260119153538,
        sql: "ALTER TABLE \"collections\" ADD \"language\" character varying",
    },
    Migration {
        version: 20260127141459,
        sql: "ALTER TABLE \"accounts\" ADD \"avatar_description\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20260127141820,
        sql: "ALTER TABLE \"accounts\" ADD \"header_description\" character varying DEFAULT '' NOT NULL",
    },
    Migration {
        version: 20260209142402,
        sql: "",
    },
    Migration {
        version: 20260209143308,
        sql: "",
    },
    Migration {
        version: 20260211132603,
        sql: "ALTER TABLE \"user_roles\" ADD \"require_2fa\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20260212113020,
        sql: "ALTER TABLE \"collection_items\" ADD \"uri\" character varying",
    },
    Migration {
        version: 20260212131934,
        sql: "CREATE TABLE \"collection_reports\" (\"id\" bigserial primary key, \"collection_id\" bigint NOT NULL, \"report_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_0720c1a3d6\"\nFOREIGN KEY (\"collection_id\")\n  REFERENCES \"collections\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_4a504bd5e6\"\nFOREIGN KEY (\"report_id\")\n  REFERENCES \"reports\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_collection_reports_on_collection_id\" ON \"collection_reports\" (\"collection_id\"); CREATE INDEX \"index_collection_reports_on_report_id\" ON \"collection_reports\" (\"report_id\")",
    },
    Migration {
        version: 20260217154542,
        sql: "ALTER TABLE \"accounts\" ADD \"show_media\" boolean DEFAULT TRUE NOT NULL; ALTER TABLE \"accounts\" ADD \"show_media_replies\" boolean DEFAULT TRUE NOT NULL; ALTER TABLE \"accounts\" ADD \"show_featured\" boolean DEFAULT TRUE NOT NULL",
    },
    Migration {
        version: 20260303144409,
        sql: "ALTER TABLE \"preview_cards\" ADD \"unverified_author_account_id\" bigint; ALTER TABLE \"preview_cards\" ADD CONSTRAINT \"fk_rails_6fb2119894\"\nFOREIGN KEY (\"unverified_author_account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE SET NULL; CREATE INDEX CONCURRENTLY \"index_preview_cards_on_unverified_author_account_id_and_id\" ON \"preview_cards\" (\"unverified_author_account_id\", \"id\") WHERE unverified_author_account_id IS NOT NULL",
    },
    Migration {
        version: 20260310095021,
        sql: "ALTER TABLE \"collections\" ADD \"description_html\" text; ALTER TABLE \"collections\" ALTER COLUMN \"description\" TYPE text, ALTER COLUMN \"description\" DROP NOT NULL",
    },
    Migration {
        version: 20260311152331,
        sql: "ALTER TABLE \"accounts\" ADD \"collections_url\" character varying",
    },
    Migration {
        version: 20260311212130,
        sql: "CREATE TABLE \"email_subscriptions\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"email\" character varying NOT NULL, \"locale\" character varying NOT NULL, \"confirmation_token\" character varying, \"confirmed_at\" timestamp(6), \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_282940e759\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_email_subscriptions_on_account_id\" ON \"email_subscriptions\" (\"account_id\"); CREATE UNIQUE INDEX \"index_email_subscriptions_on_confirmation_token\" ON \"email_subscriptions\" (\"confirmation_token\") WHERE confirmation_token is not null; CREATE UNIQUE INDEX \"index_email_subscriptions_on_account_id_and_email\" ON \"email_subscriptions\" (\"account_id\", \"email\")",
    },
    Migration {
        version: 20260318144837,
        sql: "UPDATE user_roles SET permissions = permissions | (1 << 21) WHERE permissions & (1 << 16) = (1 << 16)",
    },
    Migration {
        version: 20260319142348,
        sql: "CREATE TABLE \"tagged_objects\" (\"id\" bigserial primary key, \"status_id\" bigint NOT NULL, \"object_type\" character varying, \"object_id\" bigint, \"ap_type\" character varying NOT NULL, \"uri\" character varying, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_087c1d32f7\"\nFOREIGN KEY (\"status_id\")\n  REFERENCES \"statuses\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_tagged_objects_on_object\" ON \"tagged_objects\" (\"object_type\", \"object_id\"); CREATE UNIQUE INDEX \"idx_on_status_id_object_type_object_id_d6ebe374bd\" ON \"tagged_objects\" (\"status_id\", \"object_type\", \"object_id\") WHERE object_type IS NOT NULL AND object_id IS NOT NULL; CREATE UNIQUE INDEX \"index_tagged_objects_on_status_id_and_uri\" ON \"tagged_objects\" (\"status_id\", \"uri\") WHERE uri IS NOT NULL",
    },
    Migration {
        version: 20260323105645,
        sql: "CREATE TABLE \"keypairs\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"uri\" character varying NOT NULL, \"type\" integer NOT NULL, \"public_key\" character varying NOT NULL, \"private_key\" character varying, \"expires_at\" timestamp(6), \"revoked\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_f5ea7ac36a\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE); CREATE INDEX \"index_keypairs_on_account_id\" ON \"keypairs\" (\"account_id\"); CREATE UNIQUE INDEX \"index_keypairs_on_uri\" ON \"keypairs\" (\"uri\")",
    },
    Migration {
        version: 20260325151755,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_collections_on_uri\" ON \"collections\" (\"uri\") WHERE uri IS NOT NULL; CREATE UNIQUE INDEX CONCURRENTLY \"index_collection_items_on_uri\" ON \"collection_items\" (\"uri\") WHERE uri IS NOT NULL",
    },
    Migration {
        version: 20260326112324,
        sql: "DROP INDEX  IF EXISTS \"index_collection_items_on_object_uri\"",
    },
    Migration {
        version: 20260410083500,
        sql: "DELETE FROM collection_items WHERE id NOT IN (SELECT DISTINCT ON (account_id, collection_id) id FROM collection_items ORDER BY account_id, collection_id, id ASC); CREATE UNIQUE INDEX CONCURRENTLY \"index_collection_items_on_account_id_and_collection_id\" ON \"collection_items\" (\"account_id\", \"collection_id\"); DROP INDEX  IF EXISTS \"index_collection_items_on_account_id\"",
    },
    Migration {
        version: 20260415133505,
        sql: "ALTER TABLE \"collections\" ADD \"url\" character varying",
    },
    Migration {
        version: 20260420124030,
        sql: "ALTER TABLE \"user_roles\" ADD \"collection_limit\" integer DEFAULT 10 NOT NULL",
    },
    Migration {
        version: 20260423141611,
        sql: "CREATE INDEX CONCURRENTLY \"index_collection_items_on_state\" ON \"collection_items\" (\"state\") WHERE state IN (2, 3)",
    },
    Migration {
        version: 20260425144553,
        sql: "ALTER TABLE \"notification_policies\" ADD \"for_bots\" integer DEFAULT 0 NOT NULL",
    },
    Migration {
        version: 20260505155103,
        sql: "DROP INDEX  IF EXISTS \"index_email_subscriptions_on_account_id\"",
    },
    Migration {
        version: 20260611150940,
        sql: "ALTER TABLE \"bulk_imports\" ADD \"missing_status\" boolean DEFAULT FALSE NOT NULL",
    },
    Migration {
        version: 20260618114230,
        sql: "ALTER TABLE \"admin_action_logs\" ADD \"recorded_changes\" jsonb DEFAULT NULL; ALTER TABLE \"admin_action_logs\" ADD \"recorded_changes_format\" character varying",
    },
    Migration {
        version: 20260629124918,
        sql: "ALTER TABLE \"keypairs\" ALTER COLUMN \"uri\" DROP NOT NULL",
    },
    Migration {
        version: 20260629125635,
        sql: "ALTER TABLE \"keypairs\" ADD \"local_fragment\" character varying",
    },
    Migration {
        version: 20260629125939,
        sql: "",
    },
    Migration {
        version: 20260630070531,
        sql: "DROP INDEX CONCURRENTLY IF EXISTS index_keypairs_on_non_null_uri",
    },
    Migration {
        version: 20260630070600,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS index_keypairs_on_uri ON keypairs USING btree (uri)",
    },
    Migration {
        version: 20260701160541,
        sql: "ALTER INDEX \"index_keypairs_on_account_id_and_local_fragment\" RENAME TO \"old_index_keypairs_on_account_id_and_local_fragment\"",
    },
    Migration {
        version: 20260701161457,
        sql: "",
    },
    Migration {
        version: 20260701161826,
        sql: "DROP INDEX CONCURRENTLY \"old_index_keypairs_on_account_id_and_local_fragment\"",
    },
    Migration {
        version: 20260706122112,
        sql: "ALTER TABLE \"software_updates\" ADD \"end_of_support\" date",
    },
    Migration {
        version: 20260706143100,
        sql: "CREATE TABLE \"software_deprecations\" (\"id\" bigserial primary key, \"branch\" character varying NOT NULL, \"end_of_support\" date NOT NULL, \"warning_issued\" integer NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL); CREATE UNIQUE INDEX \"index_software_deprecations_on_branch\" ON \"software_deprecations\" (\"branch\")",
    },
    Migration {
        version: 20260720090737,
        sql: "ALTER TABLE \"accounts\" ALTER COLUMN \"uri\" DROP NOT NULL",
    },
    Migration {
        version: 20260720092724,
        sql: "ALTER TABLE \"accounts\" ALTER COLUMN \"uri\" DROP DEFAULT",
    },
    Migration {
        version: 20260728124057,
        sql: "ALTER TABLE \"accounts\" ADD \"requested_deletion_at\" timestamp(6)",
    },
    Migration {
        version: 20260728145403,
        sql: "CREATE MATERIALIZED VIEW \"tmp_account_summaries\" AS\n  SELECT\n  accounts.id AS account_id,\n  mode() WITHIN GROUP (ORDER BY language ASC) AS language,\n  mode() WITHIN GROUP (ORDER BY sensitive ASC) AS sensitive\nFROM accounts\nCROSS JOIN LATERAL (\n  SELECT\n    statuses.account_id,\n    statuses.language,\n    statuses.sensitive\n  FROM statuses\n  WHERE statuses.account_id = accounts.id\n    AND statuses.deleted_at IS NULL\n    AND statuses.reblog_of_id IS NULL\n  ORDER BY statuses.id DESC\n  LIMIT 20\n) t0\nWHERE accounts.suspended_at IS NULL\n  AND accounts.requested_deletion_at IS NULL\n  AND accounts.silenced_at IS NULL\n  AND accounts.moved_to_account_id IS NULL\n  AND accounts.discoverable = 't'\n  AND accounts.locked = 'f'\nGROUP BY accounts.id; ALTER INDEX \"index_account_summaries_on_account_id\" RENAME TO \"tmp_index_account_summaries_on_account_id\"; CREATE UNIQUE INDEX \"index_account_summaries_on_account_id\" ON \"tmp_account_summaries\" (\"account_id\"); DROP MATERIALIZED VIEW \"global_follow_recommendations\"; DROP MATERIALIZED VIEW \"account_summaries\"; ALTER MATERIALIZED VIEW tmp_account_summaries RENAME TO account_summaries; CREATE MATERIALIZED VIEW \"global_follow_recommendations\" AS\n  SELECT\n  account_id,\n  sum(rank) AS rank,\n  array_agg(reason) AS reason\nFROM (\n  SELECT\n    account_summaries.account_id AS account_id,\n    count(follows.id) / (1.0 + count(follows.id)) AS rank,\n    'most_followed' AS reason\n  FROM follows\n  INNER JOIN account_summaries ON account_summaries.account_id = follows.target_account_id\n  INNER JOIN users ON users.account_id = follows.account_id\n  WHERE users.current_sign_in_at >= (now() - interval '30 days')\n    AND account_summaries.sensitive = 'f'\n    AND NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions WHERE follow_recommendation_suppressions.account_id = follows.target_account_id)\n  GROUP BY account_summaries.account_id\n  HAVING count(follows.id) >= 5\n  UNION ALL\n  SELECT account_summaries.account_id AS account_id,\n         sum(status_stats.reblogs_count + status_stats.favourites_count) / (1.0 + sum(status_stats.reblogs_count + status_stats.favourites_count)) AS rank,\n         'most_interactions' AS reason\n  FROM status_stats\n  INNER JOIN statuses ON statuses.id = status_stats.status_id\n  INNER JOIN account_summaries ON account_summaries.account_id = statuses.account_id\n  WHERE statuses.id >= ((date_part('epoch', now() - interval '30 days') * 1000)::bigint << 16)\n    AND account_summaries.sensitive = 'f'\n    AND NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions WHERE follow_recommendation_suppressions.account_id = statuses.account_id)\n  GROUP BY account_summaries.account_id\n  HAVING sum(status_stats.reblogs_count + status_stats.favourites_count) >= 5\n) t0\nGROUP BY account_id\nORDER BY rank DESC; CREATE UNIQUE INDEX \"index_global_follow_recommendations_on_account_id\" ON \"global_follow_recommendations\" (\"account_id\")",
    },
    Migration {
        version: 20260803140751,
        sql: "CREATE INDEX CONCURRENTLY \"idx_on_account_id_language_sensitive_250461e1eb\" ON \"account_summaries\" (\"account_id\", \"language\", \"sensitive\")",
    },
    Migration {
        version: 20260803172525,
        sql: "CREATE INDEX CONCURRENTLY \"index_follow_requests_on_target_account_id_and_account_id\" ON \"follow_requests\" (\"target_account_id\", \"account_id\")",
    },
    Migration {
        version: 20260805130216,
        sql: "ALTER TABLE generated_annual_reports DROP CONSTRAINT fk_rails_4ca37f035c, ADD CONSTRAINT fk_rails_4ca37f035c FOREIGN KEY (account_id) REFERENCES accounts(id) ON DELETE CASCADE",
    },
    Migration {
        version: 20260812154114,
        sql: "DROP INDEX CONCURRENTLY \"index_keypairs_on_account_id\"",
    },
    Migration {
        version: 20260820142255,
        sql: "CREATE TABLE \"account_reach_filters\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"salt\" character varying NOT NULL, \"saturated\" boolean DEFAULT FALSE NOT NULL, \"bloom_filter\" bytea, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_f1ab63c96b\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE);\nCREATE UNIQUE INDEX \"index_account_reach_filters_on_account_id\" ON \"account_reach_filters\" (\"account_id\");",
    },
    Migration {
        version: 20260925094651,
        sql: "CREATE TABLE \"fasp_capabilities\" (\"id\" bigserial primary key, \"name\" character varying NOT NULL, \"version\" character varying NOT NULL, \"enabled\" boolean DEFAULT FALSE NOT NULL, \"fasp_provider_id\" bigint NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_a6c03d8c46\"\nFOREIGN KEY (\"fasp_provider_id\")\n  REFERENCES \"fasp_providers\" (\"id\")\n);\nCREATE INDEX \"index_fasp_capabilities_on_fasp_provider_id\" ON \"fasp_capabilities\" (\"fasp_provider_id\");\nCREATE UNIQUE INDEX \"idx_on_fasp_provider_id_name_version_68e2668987\" ON \"fasp_capabilities\" (\"fasp_provider_id\", \"name\", \"version\");\nINSERT INTO fasp_capabilities (fasp_provider_id, name, version, enabled, created_at, updated_at) SELECT fasp_providers.id AS fasp_provider_id, capabilities.value ->> 'id' AS name, capabilities.value ->> 'version' AS version, COALESCE((capabilities.value -> 'enabled')::boolean, false) AS enabled, fasp_providers.updated_at AS created_at, fasp_providers.updated_at AS updated_at FROM fasp_providers, jsonb_array_elements(fasp_providers.capabilities) AS capabilities;\nALTER TABLE \"fasp_providers\" DROP COLUMN \"capabilities\";",
    },
    Migration {
        version: 20260929112507,
        sql: "CREATE TABLE \"moderation_subscriptions\" (\"id\" bigserial primary key, \"name\" character varying, \"type\" integer NOT NULL, \"url\" character varying NOT NULL, \"list_action\" integer, \"priority\" integer, \"override_unattributed\" boolean DEFAULT FALSE NOT NULL, \"apply_automatically\" boolean DEFAULT FALSE NOT NULL, \"retract_automatically\" boolean DEFAULT TRUE NOT NULL, \"preserve_relationships\" boolean DEFAULT TRUE NOT NULL, \"last_synced_at\" timestamp(6), \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL);",
    },
    Migration {
        version: 20260929120312,
        sql: "CREATE TABLE \"moderation_subscription_advisories\" (\"id\" bigserial primary key, \"moderation_subscription_id\" bigint NOT NULL, \"action\" integer NOT NULL, \"target_type\" integer NOT NULL, \"target_key\" character varying NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_373d44cfb0\"\nFOREIGN KEY (\"moderation_subscription_id\")\n  REFERENCES \"moderation_subscriptions\" (\"id\")\n);\nCREATE INDEX \"idx_on_moderation_subscription_id_63d8b3a24e\" ON \"moderation_subscription_advisories\" (\"moderation_subscription_id\");\nCREATE UNIQUE INDEX \"idx_on_target_type_target_key_moderation_subscripti_c87d9b7c8a\" ON \"moderation_subscription_advisories\" (\"target_type\", \"target_key\", \"moderation_subscription_id\");",
    },
    Migration {
        version: 20260929123810,
        sql: "CREATE TABLE \"moderation_suggestions\" (\"id\" bigserial primary key, \"moderation_subscription_id\" bigint, \"state\" integer DEFAULT 0 NOT NULL, \"action\" integer NOT NULL, \"target_type\" integer NOT NULL, \"target_key\" character varying NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_189e624c8b\"\nFOREIGN KEY (\"moderation_subscription_id\")\n  REFERENCES \"moderation_subscriptions\" (\"id\")\n ON DELETE SET NULL);\nCREATE INDEX \"index_moderation_suggestions_on_moderation_subscription_id\" ON \"moderation_suggestions\" (\"moderation_subscription_id\");\nCREATE UNIQUE INDEX \"idx_on_target_type_target_key_action_4f6ab01ebc\" ON \"moderation_suggestions\" (\"target_type\", \"target_key\", \"action\");",
    },
    Migration {
        version: 20260929124143,
        sql: "ALTER TABLE \"domain_blocks\" ADD \"moderation_subscription_id\" bigint;\nCREATE INDEX CONCURRENTLY \"index_domain_blocks_on_moderation_subscription_id\" ON \"domain_blocks\" (\"moderation_subscription_id\");",
    },
    Migration {
        version: 20260929124153,
        sql: "ALTER TABLE \"domain_allows\" ADD \"moderation_subscription_id\" bigint;\nCREATE INDEX CONCURRENTLY \"index_domain_allows_on_moderation_subscription_id\" ON \"domain_allows\" (\"moderation_subscription_id\");",
    },
    Migration {
        version: 20260929124323,
        sql: "ALTER TABLE \"domain_blocks\" ADD CONSTRAINT \"fk_rails_0d4a303c6d\"\nFOREIGN KEY (\"moderation_subscription_id\")\n  REFERENCES \"moderation_subscriptions\" (\"id\")\n ON DELETE SET NULL NOT VALID;\nALTER TABLE \"domain_allows\" ADD CONSTRAINT \"fk_rails_1be18c8bad\"\nFOREIGN KEY (\"moderation_subscription_id\")\n  REFERENCES \"moderation_subscriptions\" (\"id\")\n ON DELETE SET NULL NOT VALID;",
    },
    Migration {
        version: 20260929125012,
        sql: "ALTER TABLE \"domain_blocks\" VALIDATE CONSTRAINT \"fk_rails_0d4a303c6d\";\nALTER TABLE \"domain_allows\" VALIDATE CONSTRAINT \"fk_rails_1be18c8bad\";",
    },
    Migration {
        version: 20260930093209,
        sql: "ALTER TABLE \"admin_action_logs\" ADD \"moderation_subscription_id\" bigint;",
    },
    Migration {
        version: 20260930093734,
        sql: "CREATE INDEX CONCURRENTLY \"index_admin_action_logs_on_moderation_subscription_id\" ON \"admin_action_logs\" (\"moderation_subscription_id\") WHERE moderation_subscription_id IS NOT NULL;",
    },
    Migration {
        version: 20261013133732,
        sql: "CREATE TABLE \"admin_server_checks\" (\"id\" bigserial primary key, \"key\" character varying NOT NULL, \"status\" smallint DEFAULT 0 NOT NULL, \"severity\" smallint DEFAULT 0 NOT NULL, \"ignored\" boolean DEFAULT FALSE NOT NULL, \"data\" jsonb, \"checked_at\" timestamp(6), \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL);\nCREATE UNIQUE INDEX \"index_admin_server_checks_on_key\" ON \"admin_server_checks\" (\"key\");",
    },
    Migration {
        version: 20261013134454,
        sql: "ALTER TABLE \"account_warning_presets\" ADD \"action_category\" character varying DEFAULT 'all_actions' NOT NULL;",
    },
    Migration {
        version: 20261112113100,
        sql: "ALTER TABLE \"account_warnings\" ADD \"include_rule_violations\" boolean DEFAULT TRUE NOT NULL;",
    },
    Migration {
        version: 20261120134347,
        sql: "DROP INDEX  \"index_fasp_capabilities_on_fasp_provider_id\";",
    },
    Migration {
        version: 20261123103147,
        sql: "ALTER TABLE \"relays\" ADD \"uri\" character varying DEFAULT '' NOT NULL;\nALTER TABLE \"relays\" ADD \"direction\" integer DEFAULT 0 NOT NULL;\nALTER TABLE \"relays\" ADD \"requires_opt_in\" boolean DEFAULT FALSE NOT NULL;",
    },
    Migration {
        version: 20261123115445,
        sql: "CREATE TABLE \"relay_preferences\" (\"id\" bigserial primary key, \"account_id\" bigint NOT NULL, \"relay_id\" bigint NOT NULL, \"enabled\" boolean DEFAULT FALSE NOT NULL, \"created_at\" timestamp(6) NOT NULL, \"updated_at\" timestamp(6) NOT NULL, CONSTRAINT \"fk_rails_e71924b6bf\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE, CONSTRAINT \"fk_rails_5f785ca5e2\"\nFOREIGN KEY (\"relay_id\")\n  REFERENCES \"relays\" (\"id\")\n ON DELETE CASCADE);\nCREATE INDEX \"index_relay_preferences_on_relay_id\" ON \"relay_preferences\" (\"relay_id\");\nCREATE UNIQUE INDEX \"index_relay_preferences_on_account_id_and_relay_id\" ON \"relay_preferences\" (\"account_id\", \"relay_id\");",
    },
    Migration {
        version: 20261123122202,
        sql: "ALTER TABLE \"relays\" ADD \"account_id\" bigint;\nALTER TABLE \"relays\" ADD CONSTRAINT \"fk_rails_e2475c1454\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE;",
    },
];

pub static POST_MIGRATIONS: [Migration; 82] = [
    Migration {
        version: 20180813113448,
        sql: "ALTER TABLE \"statuses\" DROP COLUMN \"reblogs_count\"; ALTER TABLE \"statuses\" DROP COLUMN \"favourites_count\"",
    },
    Migration {
        version: 20181116184611,
        sql: "ALTER TABLE \"accounts\" DROP COLUMN \"statuses_count\"; ALTER TABLE \"accounts\" DROP COLUMN \"following_count\"; ALTER TABLE \"accounts\" DROP COLUMN \"followers_count\"",
    },
    Migration {
        version: 20190511152737,
        sql: "UPDATE accounts a SET suspended_at = d.created_at FROM domain_blocks d WHERE lower(a.domain) = lower(d.domain) AND d.severity = 1 AND a.suspended = true; UPDATE accounts a SET silenced_at = d.created_at FROM domain_blocks d WHERE lower(a.domain) = lower(d.domain) AND d.severity = 0 AND a.silenced = true; UPDATE accounts SET suspended_at = CURRENT_TIMESTAMP WHERE suspended = true AND suspended_at IS NULL; UPDATE accounts SET silenced_at = CURRENT_TIMESTAMP WHERE silenced = true AND silenced_at IS NULL; ALTER TABLE \"accounts\" DROP COLUMN \"suspended\"; ALTER TABLE \"accounts\" DROP COLUMN \"silenced\"",
    },
    Migration {
        version: 20190519130537,
        sql: "DELETE FROM statuses boost USING statuses boosted WHERE boost.reblog_of_id = boosted.id AND boost.id > 101746055577600000 AND (boost.local = true OR boost.uri IS NULL) AND boost.visibility IN (0, 1) AND boosted.visibility = 2",
    },
    Migration {
        version: 20190706233204,
        sql: "DROP TABLE \"stream_entries\"",
    },
    Migration {
        version: 20190715031050,
        sql: "DROP TABLE \"subscriptions\"",
    },
    Migration {
        version: 20190901040524,
        sql: "ALTER TABLE \"tags\" DROP COLUMN \"score\"; ALTER TABLE \"tags\" DROP COLUMN \"last_trend_at\"",
    },
    Migration {
        version: 20190927124642,
        sql: "UPDATE session_activations SET web_push_subscription_id = NULL WHERE web_push_subscription_id IN (SELECT id FROM web_push_subscriptions WHERE endpoint = '' OR key_p256dh = '' OR key_auth = ''); DELETE FROM web_push_subscriptions WHERE endpoint = '' OR key_p256dh = '' OR key_auth = ''",
    },
    Migration {
        version: 20200917193528,
        sql: "UPDATE notifications SET type = 'mention' WHERE activity_type = 'Mention' AND type IS NULL; UPDATE notifications SET type = 'reblog' WHERE activity_type = 'Status' AND type IS NULL; UPDATE notifications SET type = 'follow' WHERE activity_type = 'Follow' AND type IS NULL; UPDATE notifications SET type = 'follow_request' WHERE activity_type = 'FollowRequest' AND type IS NULL; UPDATE notifications SET type = 'favourite' WHERE activity_type = 'Favourite' AND type IS NULL; UPDATE notifications SET type = 'poll' WHERE activity_type = 'Poll' AND type IS NULL",
    },
    Migration {
        version: 20200917222734,
        sql: "DROP INDEX  \"account_activity\"; DROP INDEX  \"index_notifications_on_account_id_and_id\"",
    },
    Migration {
        version: 20201017234926,
        sql: "UPDATE accounts SET suspension_origin = 0 WHERE suspended_at IS NOT NULL AND suspension_origin IS NULL",
    },
    Migration {
        version: 20210308133107,
        sql: "ALTER TABLE \"accounts\" DROP COLUMN \"subscription_expires_at\"",
    },
    Migration {
        version: 20210502233513,
        sql: "DROP TABLE \"account_tag_stats\"",
    },
    Migration {
        version: 20210507001928,
        sql: "ALTER TABLE \"accounts\" DROP COLUMN \"secret\"; ALTER TABLE \"accounts\" DROP COLUMN \"remote_url\"; ALTER TABLE \"accounts\" DROP COLUMN \"salmon_url\"; ALTER TABLE \"accounts\" DROP COLUMN \"hub_url\"",
    },
    Migration {
        version: 20210526193025,
        sql: "ALTER TABLE \"account_stats\" DROP COLUMN \"lock_version\"",
    },
    Migration {
        version: 20210616214135,
        sql: "ALTER TABLE \"users\" DROP COLUMN \"current_sign_in_ip\"; ALTER TABLE \"users\" DROP COLUMN \"last_sign_in_ip\"",
    },
    Migration {
        version: 20210808071221,
        sql: "DELETE FROM account_notes WHERE NOT EXISTS (SELECT 1 FROM users WHERE users.account_id = account_notes.account_id)",
    },
    Migration {
        version: 20211126000907,
        sql: "DROP TABLE \"account_identity_proofs\"",
    },
    Migration {
        version: 20220109213908,
        sql: "ALTER TABLE \"reports\" DROP COLUMN \"action_taken\"",
    },
    Migration {
        version: 20220118183010,
        sql: "DROP INDEX  \"index_users_on_remember_token\"",
    },
    Migration {
        version: 20220118183123,
        sql: "ALTER TABLE \"users\" DROP COLUMN \"remember_token\"; ALTER TABLE \"users\" DROP COLUMN \"remember_created_at\"",
    },
    Migration {
        version: 20220202201015,
        sql: "ALTER TABLE \"accounts\" DROP COLUMN \"trust_level\"",
    },
    Migration {
        version: 20220303203437,
        sql: "ALTER TABLE \"status_edits\" DROP COLUMN \"media_attachments_changed\"",
    },
    Migration {
        version: 20220307083603,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_conversations_on_uri_new\" ON \"conversations\" (\"uri\" text_pattern_ops) WHERE uri IS NOT NULL; DROP INDEX  \"index_conversations_on_uri\"; ALTER INDEX \"index_conversations_on_uri_new\" RENAME TO \"index_conversations_on_uri\"",
    },
    Migration {
        version: 20220310060545,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_in_reply_to_account_id_new\" ON \"statuses\" (\"in_reply_to_account_id\") WHERE in_reply_to_account_id IS NOT NULL; DROP INDEX  \"index_statuses_on_in_reply_to_account_id\"; ALTER INDEX \"index_statuses_on_in_reply_to_account_id_new\" RENAME TO \"index_statuses_on_in_reply_to_account_id\"",
    },
    Migration {
        version: 20220310060556,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_on_in_reply_to_id_new\" ON \"statuses\" (\"in_reply_to_id\") WHERE in_reply_to_id IS NOT NULL; DROP INDEX  \"index_statuses_on_in_reply_to_id\"; ALTER INDEX \"index_statuses_on_in_reply_to_id_new\" RENAME TO \"index_statuses_on_in_reply_to_id\"",
    },
    Migration {
        version: 20220310060614,
        sql: "CREATE INDEX CONCURRENTLY \"index_media_attachments_on_scheduled_status_id_new\" ON \"media_attachments\" (\"scheduled_status_id\") WHERE scheduled_status_id IS NOT NULL; DROP INDEX  \"index_media_attachments_on_scheduled_status_id\"; ALTER INDEX \"index_media_attachments_on_scheduled_status_id_new\" RENAME TO \"index_media_attachments_on_scheduled_status_id\"",
    },
    Migration {
        version: 20220310060626,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_media_attachments_on_shortcode_new\" ON \"media_attachments\" (\"shortcode\" text_pattern_ops) WHERE shortcode IS NOT NULL; DROP INDEX  \"index_media_attachments_on_shortcode\"; ALTER INDEX \"index_media_attachments_on_shortcode_new\" RENAME TO \"index_media_attachments_on_shortcode\"",
    },
    Migration {
        version: 20220310060641,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_users_on_reset_password_token_new\" ON \"users\" (\"reset_password_token\" text_pattern_ops) WHERE reset_password_token IS NOT NULL; DROP INDEX  \"index_users_on_reset_password_token\"; ALTER INDEX \"index_users_on_reset_password_token_new\" RENAME TO \"index_users_on_reset_password_token\"",
    },
    Migration {
        version: 20220310060653,
        sql: "CREATE INDEX CONCURRENTLY \"index_users_on_created_by_application_id_new\" ON \"users\" (\"created_by_application_id\") WHERE created_by_application_id IS NOT NULL; DROP INDEX  \"index_users_on_created_by_application_id\"; ALTER INDEX \"index_users_on_created_by_application_id_new\" RENAME TO \"index_users_on_created_by_application_id\"",
    },
    Migration {
        version: 20220310060706,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_statuses_on_uri_new\" ON \"statuses\" (\"uri\" text_pattern_ops) WHERE uri IS NOT NULL; DROP INDEX  \"index_statuses_on_uri\"; ALTER INDEX \"index_statuses_on_uri_new\" RENAME TO \"index_statuses_on_uri\"",
    },
    Migration {
        version: 20220310060722,
        sql: "CREATE INDEX CONCURRENTLY \"index_accounts_on_moved_to_account_id_new\" ON \"accounts\" (\"moved_to_account_id\") WHERE moved_to_account_id IS NOT NULL; DROP INDEX  \"index_accounts_on_moved_to_account_id\"; ALTER INDEX \"index_accounts_on_moved_to_account_id_new\" RENAME TO \"index_accounts_on_moved_to_account_id\"",
    },
    Migration {
        version: 20220310060740,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"index_oauth_access_tokens_on_refresh_token_new\" ON \"oauth_access_tokens\" (\"refresh_token\" text_pattern_ops) WHERE refresh_token IS NOT NULL; DROP INDEX  \"index_oauth_access_tokens_on_refresh_token\"; ALTER INDEX \"index_oauth_access_tokens_on_refresh_token_new\" RENAME TO \"index_oauth_access_tokens_on_refresh_token\"",
    },
    Migration {
        version: 20220310060750,
        sql: "CREATE INDEX CONCURRENTLY \"index_accounts_on_url_new\" ON \"accounts\" (\"url\" text_pattern_ops) WHERE url IS NOT NULL; DROP INDEX  \"index_accounts_on_url\"; ALTER INDEX \"index_accounts_on_url_new\" RENAME TO \"index_accounts_on_url\"",
    },
    Migration {
        version: 20220310060809,
        sql: "CREATE INDEX CONCURRENTLY \"index_oauth_access_tokens_on_resource_owner_id_new\" ON \"oauth_access_tokens\" (\"resource_owner_id\") WHERE resource_owner_id IS NOT NULL; DROP INDEX  \"index_oauth_access_tokens_on_resource_owner_id\"; ALTER INDEX \"index_oauth_access_tokens_on_resource_owner_id_new\" RENAME TO \"index_oauth_access_tokens_on_resource_owner_id\"",
    },
    Migration {
        version: 20220310060833,
        sql: "CREATE INDEX CONCURRENTLY \"index_announcement_reactions_on_custom_emoji_id_new\" ON \"announcement_reactions\" (\"custom_emoji_id\") WHERE custom_emoji_id IS NOT NULL; DROP INDEX  \"index_announcement_reactions_on_custom_emoji_id\"; ALTER INDEX \"index_announcement_reactions_on_custom_emoji_id_new\" RENAME TO \"index_announcement_reactions_on_custom_emoji_id\"",
    },
    Migration {
        version: 20220310060854,
        sql: "CREATE INDEX CONCURRENTLY \"index_appeals_on_approved_by_account_id_new\" ON \"appeals\" (\"approved_by_account_id\") WHERE approved_by_account_id IS NOT NULL; DROP INDEX  \"index_appeals_on_approved_by_account_id\"; ALTER INDEX \"index_appeals_on_approved_by_account_id_new\" RENAME TO \"index_appeals_on_approved_by_account_id\"",
    },
    Migration {
        version: 20220310060913,
        sql: "CREATE INDEX CONCURRENTLY \"index_account_migrations_on_target_account_id_new\" ON \"account_migrations\" (\"target_account_id\") WHERE target_account_id IS NOT NULL; DROP INDEX  \"index_account_migrations_on_target_account_id\"; ALTER INDEX \"index_account_migrations_on_target_account_id_new\" RENAME TO \"index_account_migrations_on_target_account_id\"",
    },
    Migration {
        version: 20220310060926,
        sql: "CREATE INDEX CONCURRENTLY \"index_appeals_on_rejected_by_account_id_new\" ON \"appeals\" (\"rejected_by_account_id\") WHERE rejected_by_account_id IS NOT NULL; DROP INDEX  \"index_appeals_on_rejected_by_account_id\"; ALTER INDEX \"index_appeals_on_rejected_by_account_id_new\" RENAME TO \"index_appeals_on_rejected_by_account_id\"",
    },
    Migration {
        version: 20220310060939,
        sql: "CREATE INDEX CONCURRENTLY \"index_list_accounts_on_follow_id_new\" ON \"list_accounts\" (\"follow_id\") WHERE follow_id IS NOT NULL; DROP INDEX  \"index_list_accounts_on_follow_id\"; ALTER INDEX \"index_list_accounts_on_follow_id_new\" RENAME TO \"index_list_accounts_on_follow_id\"",
    },
    Migration {
        version: 20220310060959,
        sql: "CREATE INDEX CONCURRENTLY \"index_web_push_subscriptions_on_access_token_id_new\" ON \"web_push_subscriptions\" (\"access_token_id\") WHERE access_token_id IS NOT NULL; DROP INDEX  \"index_web_push_subscriptions_on_access_token_id\"; ALTER INDEX \"index_web_push_subscriptions_on_access_token_id_new\" RENAME TO \"index_web_push_subscriptions_on_access_token_id\"",
    },
    Migration {
        version: 20220429101025,
        sql: "ALTER TABLE \"email_domain_blocks\" DROP COLUMN \"ips\"; ALTER TABLE \"email_domain_blocks\" DROP COLUMN \"last_refresh_at\"",
    },
    Migration {
        version: 20220429101850,
        sql: "DELETE FROM email_domain_blocks WHERE parent_id IS NOT NULL",
    },
    Migration {
        version: 20220527114923,
        sql: "ALTER TABLE \"users\" DROP COLUMN \"filtered_languages\"",
    },
    Migration {
        version: 20220613110802,
        sql: "ALTER TABLE \"custom_filters\" DROP COLUMN \"whole_word\"",
    },
    Migration {
        version: 20220613110903,
        sql: "ALTER TABLE \"custom_filters\" DROP COLUMN \"irreversible\"",
    },
    Migration {
        version: 20220617202502,
        sql: "INSERT INTO user_roles (id, permissions, created_at, updated_at) VALUES (-99, 65536, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT DO NOTHING; INSERT INTO user_roles (name, position, highlighted, permissions, created_at, updated_at) SELECT 'Moderator', 10, true, 1308, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP WHERE NOT EXISTS (SELECT 1 FROM user_roles WHERE name = 'Moderator'); INSERT INTO user_roles (name, position, highlighted, permissions, created_at, updated_at) SELECT 'Admin', 100, true, 983036, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP WHERE NOT EXISTS (SELECT 1 FROM user_roles WHERE name = 'Admin'); INSERT INTO user_roles (name, position, highlighted, permissions, created_at, updated_at) SELECT 'Owner', 1000, true, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP WHERE NOT EXISTS (SELECT 1 FROM user_roles WHERE name = 'Owner'); UPDATE users SET role_id = (SELECT id FROM user_roles WHERE name = 'Owner') WHERE admin = true; UPDATE users SET role_id = (SELECT id FROM user_roles WHERE name = 'Moderator') WHERE moderator = true",
    },
    Migration {
        version: 20220704024901,
        sql: "UPDATE user_roles SET permissions = permissions & ~65536 WHERE id = -99 AND COALESCE((SELECT value FROM settings WHERE var = 'min_invite_role'), '--- user') NOT LIKE '--- user%'; UPDATE user_roles SET highlighted = COALESCE((SELECT value FROM settings WHERE var = 'show_staff_badge'), '--- false') LIKE '--- true%' WHERE name IN ('Owner', 'Admin', 'Moderator'); UPDATE user_roles SET permissions = permissions | 65536 WHERE name IN ('Admin', 'Moderator') AND COALESCE((SELECT value FROM settings WHERE var = 'min_invite_role'), '--- user') LIKE ANY (ARRAY['--- admin%', '--- moderator%']); UPDATE user_roles SET permissions = permissions | 65536 WHERE name = 'Moderator' AND COALESCE((SELECT value FROM settings WHERE var = 'min_invite_role'), '--- user') LIKE '--- moderator%'",
    },
    Migration {
        version: 20220729171123,
        sql: "SELECT setval('custom_filter_keywords_id_seq', COALESCE((SELECT MAX(id) FROM custom_filter_keywords), 1))",
    },
    Migration {
        version: 20220824164532,
        sql: "ALTER TABLE \"admin_action_logs\" DROP COLUMN \"recorded_changes\"",
    },
    Migration {
        version: 20221101190723,
        sql: "UPDATE admin_action_logs l SET human_identifier = a.username || CASE WHEN a.domain IS NULL THEN '' ELSE '@' || a.domain END FROM accounts a WHERE l.target_type = 'Account' AND l.target_id = a.id AND l.human_identifier IS NULL; UPDATE admin_action_logs l SET human_identifier = a.username || CASE WHEN a.domain IS NULL THEN '' ELSE '@' || a.domain END, route_param = a.id::text FROM users u JOIN accounts a ON a.id = u.account_id WHERE l.target_type = 'User' AND l.target_id = u.id AND l.human_identifier IS NULL; UPDATE admin_action_logs SET human_identifier = target_id::text WHERE target_type = 'Report' AND human_identifier IS NULL; UPDATE admin_action_logs l SET human_identifier = d.domain FROM domain_blocks d WHERE l.target_type = 'DomainBlock' AND l.target_id = d.id; UPDATE admin_action_logs l SET human_identifier = d.domain FROM domain_allows d WHERE l.target_type = 'DomainAllow' AND l.target_id = d.id; UPDATE admin_action_logs l SET human_identifier = d.domain FROM email_domain_blocks d WHERE l.target_type = 'EmailDomainBlock' AND l.target_id = d.id; UPDATE admin_action_logs l SET human_identifier = d.domain FROM unavailable_domains d WHERE l.target_type = 'UnavailableDomain' AND l.target_id = d.id; UPDATE admin_action_logs l SET human_identifier = s.shortcode FROM custom_emojis s WHERE l.target_type = 'CustomEmoji' AND l.target_id = s.id; UPDATE admin_action_logs l SET human_identifier = c.canonical_email_hash FROM canonical_email_blocks c WHERE l.target_type = 'CanonicalEmailBlock' AND l.target_id = c.id; UPDATE admin_action_logs l SET human_identifier = an.text FROM announcements an WHERE l.target_type = 'Announcement' AND l.target_id = an.id; UPDATE admin_action_logs l SET human_identifier = ip.ip::text || '/' || masklen(ip.ip) FROM ip_blocks ip WHERE l.target_type = 'IpBlock' AND l.target_id = ip.id",
    },
    Migration {
        version: 20221206114142,
        sql: "UPDATE admin_action_logs l SET human_identifier = a.username || CASE WHEN a.domain IS NULL THEN '' ELSE '@' || a.domain END FROM accounts a WHERE l.target_type = 'Account' AND l.target_id = a.id AND l.human_identifier IS NULL; UPDATE admin_action_logs l SET human_identifier = a.username || CASE WHEN a.domain IS NULL THEN '' ELSE '@' || a.domain END, route_param = a.id::text FROM users u JOIN accounts a ON a.id = u.account_id WHERE l.target_type = 'User' AND l.target_id = u.id AND l.human_identifier IS NULL; UPDATE admin_action_logs SET human_identifier = target_id::text WHERE target_type = 'Report' AND human_identifier IS NULL",
    },
    Migration {
        version: 20230803082451,
        sql: "CREATE UNIQUE INDEX CONCURRENTLY \"preview_cards_statuses_pkey\" ON \"preview_cards_statuses\" (\"status_id\", \"preview_card_id\")",
    },
    Migration {
        version: 20230803112520,
        sql: "ALTER TABLE preview_cards_statuses ADD PRIMARY KEY USING INDEX preview_cards_statuses_pkey",
    },
    Migration {
        version: 20230811103651,
        sql: "DROP INDEX  IF EXISTS \"index_preview_cards_statuses_on_status_id_and_preview_card_id\"",
    },
    Migration {
        version: 20230818142253,
        sql: "DROP MATERIALIZED VIEW \"follow_recommendations\"",
    },
    Migration {
        version: 20230904134623,
        sql: "",
    },
    Migration {
        version: 20240307180905,
        sql: "",
    },
    Migration {
        version: 20240321160706,
        sql: "INSERT INTO notification_policies (account_id, filter_not_followers, filter_not_following, filter_private_mentions, created_at, updated_at) SELECT u.account_id, COALESCE((u.settings::jsonb ->> 'interactions.must_be_follower')::boolean, false), COALESCE((u.settings::jsonb ->> 'interactions.must_be_following')::boolean, false), COALESCE((u.settings::jsonb ->> 'interactions.must_be_following_dm')::boolean, false), CURRENT_TIMESTAMP, CURRENT_TIMESTAMP FROM users u WHERE u.settings IS NOT NULL AND NOT EXISTS (SELECT 1 FROM notification_policies p WHERE p.account_id = u.account_id) AND (COALESCE((u.settings::jsonb ->> 'interactions.must_be_follower')::boolean, false) OR COALESCE((u.settings::jsonb ->> 'interactions.must_be_following')::boolean, false) OR NOT COALESCE((u.settings::jsonb ->> 'interactions.must_be_following_dm')::boolean, false))",
    },
    Migration {
        version: 20240322130318,
        sql: "ALTER TABLE \"account_relationship_severance_events\" DROP COLUMN \"relationships_count\"",
    },
    Migration {
        version: 20240322161611,
        sql: "ALTER TABLE \"users\" DROP COLUMN \"admin\"; ALTER TABLE \"users\" DROP COLUMN \"moderator\"",
    },
    Migration {
        version: 20240603195202,
        sql: "UPDATE oauth_applications SET scopes = replace(scopes, 'read:me', 'profile') WHERE scopes LIKE '%read:me%'; UPDATE oauth_access_tokens SET scopes = replace(scopes, 'read:me', 'profile') WHERE scopes LIKE '%read:me%'",
    },
    Migration {
        version: 20240712064044,
        sql: "DELETE FROM notification_requests WHERE dismissed; ALTER TABLE \"notification_requests\" DROP COLUMN \"dismissed\"",
    },
    Migration {
        version: 20240720140205,
        sql: "DROP TABLE \"system_keys\"; DROP TABLE \"one_time_keys\"; DROP TABLE \"encrypted_messages\"; DROP TABLE \"devices\"; ALTER TABLE \"accounts\" DROP COLUMN \"devices_url\"",
    },
    Migration {
        version: 20240808124339,
        sql: "UPDATE notification_policies SET for_not_following = CASE filter_not_following WHEN true THEN 1 ELSE 0 END, for_not_followers = CASE filter_not_followers WHEN true THEN 1 ELSE 0 END, for_new_accounts = CASE filter_new_accounts WHEN true THEN 1 ELSE 0 END, for_private_mentions = CASE filter_private_mentions WHEN true THEN 1 ELSE 0 END",
    },
    Migration {
        version: 20240808125420,
        sql: "ALTER TABLE \"notification_policies\" DROP COLUMN \"filter_not_following\"; ALTER TABLE \"notification_policies\" DROP COLUMN \"filter_not_followers\"; ALTER TABLE \"notification_policies\" DROP COLUMN \"filter_new_accounts\"; ALTER TABLE \"notification_policies\" DROP COLUMN \"filter_private_mentions\"",
    },
    Migration {
        version: 20240916190140,
        sql: "UPDATE oauth_applications SET scopes = trim(replace(scopes, 'crypto', '')) WHERE scopes LIKE '%crypto%'; UPDATE oauth_access_tokens SET scopes = trim(replace(scopes, 'crypto', '')) WHERE scopes LIKE '%crypto%'",
    },
    Migration {
        version: 20241123160722,
        sql: "",
    },
    Migration {
        version: 20241205135925,
        sql: "DELETE FROM settings WHERE thing_type IS NOT NULL AND thing_id IS NOT NULL; DELETE FROM settings WHERE var IN ('notification_emails', 'interactions', 'boost_modal', 'auto_play_gif', 'delete_modal', 'system_font_ui', 'default_sensitive', 'unfollow_modal', 'reduce_motion', 'display_sensitive_media', 'hide_network', 'expand_spoilers', 'display_media', 'aggregate_reblogs', 'show_application', 'advanced_layout', 'use_blurhash', 'use_pending_items'); CREATE UNIQUE INDEX CONCURRENTLY \"index_settings_on_var\" ON \"settings\" (\"var\"); DROP INDEX  IF EXISTS \"index_settings_on_thing_type_and_thing_id_and_var\"; ALTER TABLE \"settings\" DROP COLUMN \"thing_type\"; ALTER TABLE \"settings\" DROP COLUMN \"thing_id\"",
    },
    Migration {
        version: 20250129144440,
        sql: "CREATE INDEX CONCURRENTLY \"index_statuses_public_20250129\" ON \"statuses\" (\"id\" DESC, \"language\", \"account_id\") WHERE deleted_at IS NULL AND visibility = 0 AND reblog_of_id IS NULL AND ((NOT reply) OR (in_reply_to_account_id = account_id))",
    },
    Migration {
        version: 20250129144813,
        sql: "DROP INDEX CONCURRENTLY \"index_statuses_public_20200119\"",
    },
    Migration {
        version: 20250520192024,
        sql: "ALTER TABLE \"users\" DROP COLUMN \"encrypted_otp_secret\"; ALTER TABLE \"users\" DROP COLUMN \"encrypted_otp_secret_iv\"; ALTER TABLE \"users\" DROP COLUMN \"encrypted_otp_secret_salt\"",
    },
    Migration {
        version: 20260702144128,
        sql: "",
    },
    Migration {
        version: 20260720100326,
        sql: "UPDATE accounts SET uri = NULL WHERE uri = ''",
    },
    Migration {
        version: 20260720103819,
        sql: "ALTER INDEX \"index_accounts_on_uri\" RENAME TO \"old_index_accounts_on_uri\"",
    },
    Migration {
        version: 20260720104058,
        sql: "",
    },
    Migration {
        version: 20260720113713,
        sql: "DROP INDEX CONCURRENTLY \"old_index_accounts_on_uri\"",
    },
    Migration {
        version: 20260720124731,
        sql: "DELETE FROM accounts WHERE domain IS NOT NULL AND uri IS NULL",
    },
    Migration {
        version: 20260728145507,
        sql: "UPDATE accounts SET requested_deletion_at = suspended_at, suspended_at = NULL, suspension_origin = NULL WHERE domain IS NULL AND suspended_at IS NOT NULL AND NOT EXISTS (SELECT 1 FROM users WHERE users.account_id = accounts.id) AND NOT EXISTS (SELECT 1 FROM canonical_email_blocks WHERE canonical_email_blocks.reference_account_id = accounts.id)",
    },
    Migration {
        version: 20260804081821,
        sql: "ALTER INDEX \"index_account_summaries_on_account_id\" RENAME TO \"tmp_index_account_summaries_on_account_id\"; ALTER INDEX \"idx_on_account_id_language_sensitive_250461e1eb\" RENAME TO \"tmp_idx_on_account_id_language_sensitive_250461e1eb\"; CREATE TABLE \"tmp_account_summaries\" (\"account_id\" bigserial primary key, \"language\" character varying, \"sensitive\" boolean DEFAULT FALSE NOT NULL); ALTER TABLE \"tmp_account_summaries\" ADD CONSTRAINT \"fk_rails_1f3972bd43\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; CREATE INDEX \"idx_on_account_id_language_sensitive_250461e1eb\" ON \"tmp_account_summaries\" (\"account_id\", \"language\", \"sensitive\"); ALTER INDEX \"index_global_follow_recommendations_on_account_id\" RENAME TO \"tmp_index_global_follow_recommendations_on_account_id\"; CREATE TABLE \"tmp_global_follow_recommendations\" (\"account_id\" bigserial primary key, \"rank\" decimal NOT NULL, \"reason\" character varying[] NOT NULL, \"stale\" boolean DEFAULT FALSE NOT NULL); ALTER TABLE \"tmp_global_follow_recommendations\" ADD CONSTRAINT \"fk_rails_890ea3e8f8\"\nFOREIGN KEY (\"account_id\")\n  REFERENCES \"accounts\" (\"id\")\n ON DELETE CASCADE; CREATE INDEX \"index_global_follow_recommendations_on_rank\" ON \"tmp_global_follow_recommendations\" (\"rank\"); DO $$ BEGIN IF (SELECT ispopulated FROM pg_matviews WHERE matviewname = 'account_summaries') THEN INSERT INTO tmp_account_summaries SELECT account_summaries.* FROM account_summaries INNER JOIN accounts ON accounts.id = account_summaries.account_id; END IF; IF (SELECT ispopulated FROM pg_matviews WHERE matviewname = 'global_follow_recommendations') THEN INSERT INTO tmp_global_follow_recommendations SELECT global_follow_recommendations.* FROM global_follow_recommendations INNER JOIN accounts ON accounts.id = global_follow_recommendations.account_id; END IF; END $$; DROP MATERIALIZED VIEW \"global_follow_recommendations\"; ALTER TABLE \"tmp_global_follow_recommendations\" RENAME TO \"global_follow_recommendations\"; ALTER INDEX \"tmp_global_follow_recommendations_pkey\" RENAME TO \"global_follow_recommendations_pkey\"; ALTER TABLE \"public\".\"tmp_global_follow_recommendations_account_id_seq\" RENAME TO \"global_follow_recommendations_account_id_seq\"; DROP MATERIALIZED VIEW \"account_summaries\"; ALTER TABLE \"tmp_account_summaries\" RENAME TO \"account_summaries\"; ALTER INDEX \"tmp_account_summaries_pkey\" RENAME TO \"account_summaries_pkey\"; ALTER TABLE \"public\".\"tmp_account_summaries_account_id_seq\" RENAME TO \"account_summaries_account_id_seq\"",
    },
    Migration {
        version: 20261016161747,
        sql: "ALTER TABLE \"accounts\" DROP COLUMN \"private_key\";",
    },
    Migration {
        version: 20261123145826,
        sql: "DELETE FROM relays WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE accounts.inbox_url = relays.inbox_url);\nUPDATE relays SET account_id = accounts.id, uri = accounts.uri FROM accounts WHERE accounts.inbox_url = relays.inbox_url;\nALTER TABLE \"relays\" ALTER COLUMN \"account_id\" SET NOT NULL;\nCREATE UNIQUE INDEX CONCURRENTLY \"index_relays_on_uri\" ON \"relays\" (\"uri\");",
    },
];

pub fn versions() -> impl Iterator<Item = i64> {
    MIGRATIONS
        .iter()
        .chain(&POST_MIGRATIONS)
        .map(|migration| migration.version)
}

pub async fn run(
    connection: &mut PgConnection,
    environment: &str,
    include_post: bool,
) -> Result<usize, sqlx::Error> {
    let config = crate::config::env::process();
    run_with_env(connection, environment, include_post, config).await
}

pub async fn run_with_env(
    connection: &mut PgConnection,
    environment: &str,
    include_post: bool,
    config: &crate::config::Env,
) -> Result<usize, sqlx::Error> {
    sqlx::query("CREATE TABLE IF NOT EXISTS ar_internal_metadata (key character varying NOT NULL PRIMARY KEY, value character varying, created_at timestamp(6) without time zone NOT NULL, updated_at timestamp(6) without time zone NOT NULL)")
        .execute(&mut *connection)
        .await?;
    sqlx::query("INSERT INTO ar_internal_metadata (key, value, created_at, updated_at) VALUES ('environment', $1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = EXCLUDED.updated_at")
        .bind(environment)
        .execute(&mut *connection)
        .await?;
    let installed = sqlx::query_scalar::<_, String>("SELECT version FROM schema_migrations")
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .collect::<std::collections::HashSet<_>>();
    let mut migrations: Vec<&Migration> = MIGRATIONS.iter().collect();
    if include_post {
        migrations.extend(&POST_MIGRATIONS);
        migrations.sort_by_key(|migration| migration.version);
    }
    let mut applied = 0;
    for migration in migrations {
        if installed.contains(&migration.version.to_string()) {
            continue;
        }
        let sql = migration.sql;
        if migration.version == 20170920024819 {
            migrate_timestamp_ids(connection, sql).await?;
        } else if migration.version == 20170920032311 {
            migrate_feed_reblogs(connection, config).await?;
        } else if migration.version == 20190715164535 {
            migrate_instance_actor(connection, config).await?;
        } else if migration.version == 20200407202420 {
            migrate_unavailable_inboxes(connection, config).await?;
        } else if migration.version == 20200508212852 {
            reset_unique_job_digests(config).await?;
        } else if migration.version == 20200510110808 {
            reset_web_app_secret(connection).await?;
        } else if migration.version == 20230215074423 {
            migrate_user_settings(connection).await?;
        } else if migration.version == 20250911163952 {
            migrate_default_quote_policy(connection).await?;
        } else if migration.version == 20251002140103 {
            migrate_timeline_preview_setting(connection).await?;
        } else if migration.version == 20251023210145 {
            migrate_landing_page_setting(connection).await?;
        } else if migration.version == 20260209142402 {
            migrate_default_theme_setting(connection).await?;
        } else if migration.version == 20260209143308 {
            migrate_user_theme(connection).await?;
        } else if migration.version == 20230904134623 {
            migrate_kmr_locale_settings(connection).await?;
        } else if migration.version == 20241123160722 {
            migrate_tag_trends(connection, config).await?;
        } else if migration.version == 20240307180905 {
            migrate_legacy_otp_secrets(connection, config).await?;
        } else if migration.version == 20260629125939 {
            create_keypair_index(connection, " WHERE local_fragment IS NOT NULL").await?;
        } else if migration.version == 20260701161457 {
            create_keypair_index(connection, "").await?;
        } else if migration.version == 20260702144128 {
            migrate_local_account_keypairs(connection, config).await?;
        } else if migration.version == 20260720104058 {
            create_unique_account_uri_index(connection).await?;
        } else if non_transactional(migration.version)
            || matches!(
                migration.version,
                20260929124143 | 20260929124153 | 20260930093734 | 20261123145826
            )
        {
            execute_non_transactional(connection, sql).await?;
            sqlx::query("INSERT INTO schema_migrations (version) VALUES ($1)")
                .bind(migration.version.to_string())
                .execute(&mut *connection)
                .await?;
            applied += 1;
            continue;
        } else {
            let mut transaction = connection.begin().await?;
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&mut *transaction)
                .await?;
            sqlx::query("INSERT INTO schema_migrations (version) VALUES ($1)")
                .bind(migration.version.to_string())
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
            applied += 1;
            continue;
        }
        sqlx::query("INSERT INTO schema_migrations (version) VALUES ($1)")
            .bind(migration.version.to_string())
            .execute(&mut *connection)
            .await?;
        applied += 1;
    }
    Ok(applied)
}

async fn migrate_timestamp_ids(
    connection: &mut PgConnection,
    sql: &str,
) -> Result<(), sqlx::Error> {
    let mut transaction = connection.begin().await?;
    crate::support::mastodon::snowflake::define_timestamp_id(&mut transaction).await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(&mut *transaction)
        .await?;
    crate::support::mastodon::snowflake::ensure_id_sequences_exist(&mut transaction).await?;
    transaction.commit().await
}

async fn migrate_kmr_locale_settings(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, (i64, Option<String>, Option<Vec<String>>)>(
        "SELECT id, settings, chosen_languages FROM users WHERE settings IS NOT NULL AND settings <> '{}' OR chosen_languages IS NOT NULL",
    )
    .fetch_all(&mut *connection)
    .await?;
    for (id, settings, languages) in rows {
        let mut changed = false;
        let settings = settings.map(|raw| {
            let mut value =
                serde_json::from_str::<serde_json::Value>(&raw).unwrap_or(serde_json::json!({}));
            if value
                .get("default_language")
                .and_then(serde_json::Value::as_str)
                == Some("kmr")
            {
                value["default_language"] = serde_json::Value::String("ku".to_owned());
                changed = true;
            }
            value.to_string()
        });
        let languages = languages.map(|values| {
            let mut output = Vec::new();
            for value in values {
                let value = if value == "kmr" {
                    changed = true;
                    "ku".to_owned()
                } else {
                    value
                };
                if !output.contains(&value) {
                    output.push(value);
                }
            }
            output
        });
        if changed {
            sqlx::query("UPDATE users SET settings = COALESCE($1, settings), chosen_languages = COALESCE($2, chosen_languages) WHERE id = $3")
                .bind(settings)
                .bind(languages)
                .bind(id)
                .execute(&mut *connection)
                .await?;
        }
    }
    Ok(())
}

async fn connect_redis(
    environment: &crate::config::Env,
) -> Result<redis::aio::ConnectionManager, sqlx::Error> {
    crate::config::redis::connect_with(&crate::support::redis_configuration::Config::base_in(
        environment,
        false,
    ))
    .await
    .map_err(|error| sqlx::Error::Protocol(error.to_string()))
}

async fn migrate_tag_trends(
    connection: &mut PgConnection,
    environment: &crate::config::Env,
) -> Result<(), sqlx::Error> {
    let mut redis = connect_redis(environment).await?;
    let trends: Vec<(String, f64)> = redis
        .zrange_withscores("trending_tags:all", 0, -1)
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    for (tag_id, score) in trends {
        let allowed: Option<f64> = redis
            .zscore("trending_tags:allowed", &tag_id)
            .await
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let tag_id = tag_id
            .parse::<i64>()
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        sqlx::query("INSERT INTO tag_trends (tag_id, score, rank, allowed, language) VALUES ($1, $2, 0, $3, '') ON CONFLICT (tag_id, language) DO UPDATE SET score = EXCLUDED.score, allowed = EXCLUDED.allowed")
            .bind(tag_id)
            .bind(score)
            .bind(allowed.is_some())
            .execute(&mut *connection)
            .await?;
    }
    sqlx::query("WITH ranked AS (SELECT id, row_number() OVER (ORDER BY score DESC, id) AS position FROM tag_trends) UPDATE tag_trends SET rank = ranked.position FROM ranked WHERE tag_trends.id = ranked.id")
        .execute(&mut *connection)
        .await?;
    let _: usize = redis
        .del(&["trending_tags:allowed", "trending_tags:all"])
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    Ok(())
}

async fn migrate_legacy_otp_secrets(
    connection: &mut PgConnection,
    environment: &crate::config::Env,
) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, (i64, Option<String>, Option<String>, Option<String>)>(
        "SELECT id, encrypted_otp_secret, encrypted_otp_secret_iv, encrypted_otp_secret_salt FROM users WHERE otp_required_for_login = true AND otp_secret IS NULL",
    )
    .fetch_all(&mut *connection)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let secret = crate::config::env::get(environment, "OTP_SECRET").ok_or_else(|| {
        sqlx::Error::Protocol(
            "OTP_SECRET is required to migrate legacy two-factor secrets".to_owned(),
        )
    })?;
    for (id, encrypted, iv, salt) in rows {
        let (Some(encrypted), Some(iv), Some(salt)) = (encrypted, iv, salt) else {
            continue;
        };
        let raw = crate::vendor::base64::decode64(&encrypted);
        if raw.len() < 16 {
            continue;
        }
        let ciphertext = &raw[..raw.len() - 16];
        let tag = &raw[raw.len() - 16..];
        let mut key = [0_u8; 32];
        openssl::pkcs5::pbkdf2_hmac(
            secret.as_bytes(),
            &crate::vendor::base64::decode64(&salt),
            2000,
            MessageDigest::sha1(),
            &mut key,
        )
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let mut crypter = Crypter::new(
            Cipher::aes_256_gcm(),
            Mode::Decrypt,
            &key,
            Some(&crate::vendor::base64::decode64(&iv)),
        )
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        crypter
            .set_tag(tag)
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let mut plaintext = vec![0_u8; ciphertext.len() + Cipher::aes_256_gcm().block_size()];
        let count = crypter
            .update(ciphertext, &mut plaintext)
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let count = count
            + crypter
                .finalize(&mut plaintext[count..])
                .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        plaintext.truncate(count);
        let value = String::from_utf8(plaintext)
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        sqlx::query("UPDATE users SET otp_secret = $1 WHERE id = $2")
            .bind(value)
            .bind(id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

async fn create_keypair_index(
    connection: &mut PgConnection,
    predicate: &str,
) -> Result<(), sqlx::Error> {
    let create = format!(
        "CREATE UNIQUE INDEX CONCURRENTLY index_keypairs_on_account_id_and_local_fragment \
         ON keypairs (account_id, local_fragment){predicate}"
    );
    if sqlx::raw_sql(sqlx::AssertSqlSafe(&*create))
        .execute(&mut *connection)
        .await
        .is_err()
    {
        sqlx::raw_sql("REINDEX INDEX CONCURRENTLY index_keypairs_on_account_id_and_local_fragment")
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

async fn migrate_local_account_keypairs(
    connection: &mut PgConnection,
    config: &crate::config::Env,
) -> Result<(), sqlx::Error> {
    use crate::vendor::active_record_encryption;
    let encryption = active_record_encryption::Config::from_env(config);
    let accounts: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, public_key, private_key FROM accounts \
         WHERE domain IS NULL AND private_key IS NOT NULL ORDER BY id",
    )
    .fetch_all(&mut *connection)
    .await?;
    for (account_id, public_key, private_key) in accounts {
        let stored_private_key = match &encryption {
            Some(encryption) => {
                active_record_encryption::encrypt(&private_key, &encryption.encryption_key())
                    .map_err(|error| sqlx::Error::Protocol(error.to_string()))?
            }
            None => private_key,
        };
        sqlx::query(
            "INSERT INTO keypairs \
             (account_id, local_fragment, type, public_key, private_key, revoked, created_at, updated_at) \
             VALUES ($1, '#main-key', 0, $2, $3, false, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) \
             ON CONFLICT (account_id, local_fragment) DO UPDATE SET type = EXCLUDED.type, \
             public_key = EXCLUDED.public_key, private_key = EXCLUDED.private_key, \
             updated_at = EXCLUDED.updated_at",
        )
        .bind(account_id)
        .bind(public_key)
        .bind(stored_private_key)
        .execute(&mut *connection)
        .await?;
    }
    sqlx::query(
        "UPDATE accounts SET public_key = '', private_key = NULL \
         WHERE domain IS NULL AND private_key IS NOT NULL",
    )
    .execute(&mut *connection)
    .await?;
    Ok(())
}

async fn create_unique_account_uri_index(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let created = sqlx::raw_sql(
        "CREATE UNIQUE INDEX CONCURRENTLY index_accounts_on_uri ON accounts USING btree (uri)",
    )
    .execute(&mut *connection)
    .await;
    match created {
        Ok(_) => return Ok(()),
        Err(error) if crate::error::is_unique_violation(&error) => {}
        Err(error) => {
            sqlx::raw_sql("DROP INDEX IF EXISTS index_accounts_on_uri")
                .execute(&mut *connection)
                .await?;
            return Err(error);
        }
    }
    loop {
        deduplicate_account_uris(connection).await?;
        match sqlx::raw_sql("REINDEX INDEX CONCURRENTLY index_accounts_on_uri")
            .execute(&mut *connection)
            .await
        {
            Ok(_) => return Ok(()),
            Err(error) if crate::error::is_unique_violation(&error) => {}
            Err(error) => return Err(error),
        }
    }
}

const ACCOUNT_URI_MERGE_REFERENCES: crate::support::mastodon::cli::maintenance::ReferenceSpec<
    'static,
> = &[
    (
        "account_id",
        &[
            "statuses",
            "status_pins",
            "media_attachments",
            "polls",
            "reports",
            "tombstones",
            "favourites",
            "follows",
            "follow_requests",
            "blocks",
            "mutes",
            "account_moderation_notes",
            "account_pins",
            "account_stats",
            "list_accounts",
            "poll_votes",
            "mentions",
            "account_deletion_requests",
            "account_notes",
            "follow_recommendation_suppressions",
            "appeals",
            "tag_follows",
            "quotes",
            "collections",
            "collection_items",
        ],
    ),
    (
        "from_account_id",
        &[
            "notifications",
            "notification_permissions",
            "notification_requests",
        ],
    ),
    (
        "target_account_id",
        &[
            "follows",
            "follow_requests",
            "blocks",
            "mutes",
            "account_moderation_notes",
            "account_pins",
            "account_notes",
        ],
    ),
    ("reference_account_id", &["canonical_email_blocks"]),
    ("local_account_id", &["severed_relationships"]),
    ("remote_account_id", &["severed_relationships"]),
    ("quoted_account_id", &["quotes"]),
];

async fn deduplicate_account_uris(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let uris: Vec<String> = sqlx::query_scalar(
        "SELECT uri FROM accounts WHERE uri IS NOT NULL GROUP BY uri HAVING count(*) > 1",
    )
    .fetch_all(&mut *connection)
    .await?;
    for uri in uris {
        let mut ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM accounts WHERE uri = $1 \
             ORDER BY COALESCE(last_webfingered_at, 'epoch'::date), created_at, id",
        )
        .bind(&uri)
        .fetch_all(&mut *connection)
        .await?;
        let Some(reference) = ids.pop() else {
            continue;
        };
        for duplicate in ids {
            crate::support::mastodon::cli::maintenance::move_references(
                connection,
                ACCOUNT_URI_MERGE_REFERENCES,
                duplicate,
                reference,
            )
            .await?;
            sqlx::query("DELETE FROM accounts WHERE id = $1")
                .bind(duplicate)
                .execute(&mut *connection)
                .await?;
        }
    }
    Ok(())
}

async fn execute_non_transactional(
    connection: &mut PgConnection,
    sql: &str,
) -> Result<(), sqlx::Error> {
    if sql.contains("CONCURRENTLY") {
        for statement in statements(sql) {
            sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
                .execute(&mut *connection)
                .await?;
        }
    } else {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

fn statements(sql: &str) -> Vec<&str> {
    let bytes = sql.as_bytes();
    let mut statements = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\'' => {
                index = sql[index + 1..]
                    .find('\'')
                    .map_or(bytes.len(), |offset| index + offset + 2);
            }
            b'$' => {
                let tag_length = bytes[index + 1..]
                    .iter()
                    .position(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_'))
                    .filter(|length| bytes.get(index + 1 + length) == Some(&b'$'));
                match tag_length {
                    Some(length) => {
                        let tag = &sql[index..index + length + 2];
                        let body = index + tag.len();
                        index = sql[body..]
                            .find(tag)
                            .map_or(bytes.len(), |offset| body + offset + tag.len());
                    }
                    None => index += 1,
                }
            }
            b';' => {
                statements.push(sql[start..index].trim());
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    statements.push(sql[start..].trim());
    statements.retain(|statement| !statement.is_empty());
    statements
}

fn non_transactional(version: i64) -> bool {
    matches!(
        version,
        20170610000000
            | 20170716191202
            | 20170918125918
            | 20171005171936
            | 20171028221157
            | 20171107143332
            | 20171107143624
            | 20171109012327
            | 20171114080328
            | 20171122120436
            | 20171125185353
            | 20171125190735
            | 20171129172043
            | 20171130000000
            | 20171226094803
            | 20180106000232
            | 20180510230049
            | 20180514130000
            | 20180514140000
            | 20180528141303
            | 20180608213548
            | 20180609104432
            | 20180615122121
            | 20180707154237
            | 20180812173710
            | 20180813113448
            | 20180814171349
            | 20180820232245
            | 20181010141500
            | 20181017170937
            | 20181018205649
            | 20181024224956
            | 20181026034033
            | 20181116173541
            | 20181116184611
            | 20181127130500
            | 20181127165847
            | 20181207011115
            | 20181219235220
            | 20190103124754
            | 20190201012802
            | 20190306145741
            | 20190307234537
            | 20190511152737
            | 20190519130537
            | 20190529143559
            | 20190706233204
            | 20190726175042
            | 20190820003045
            | 20190823221802
            | 20190901040524
            | 20190917213523
            | 20190927124642
            | 20191001213028
            | 20191007013357
            | 20191212003415
            | 20200119112504
            | 20200312144258
            | 20200407202420
            | 20200508212852
            | 20200510110808
            | 20200620164023
            | 20200917192924
            | 20200917193528
            | 20200917222316
            | 20200917222734
            | 20201017234926
            | 20201218054746
            | 20210421121431
            | 20210425135952
            | 20210502233513
            | 20210616214135
            | 20211126000907
            | 20211231080958
            | 20220109213908
            | 20220115125341
            | 20220116202951
            | 20220118183010
            | 20220202201015
            | 20220304195405
            | 20220307083603
            | 20220309213005
            | 20220310060545
            | 20220310060556
            | 20220310060614
            | 20220310060626
            | 20220310060641
            | 20220310060653
            | 20220310060706
            | 20220310060722
            | 20220310060740
            | 20220310060750
            | 20220310060809
            | 20220310060833
            | 20220310060854
            | 20220310060913
            | 20220310060926
            | 20220310060939
            | 20220310060959
            | 20220316233212
            | 20220428112511
            | 20220428112727
            | 20220428114454
            | 20220428114902
            | 20220429101025
            | 20220429101850
            | 20220527114923
            | 20220611212541
            | 20220613110802
            | 20220613110834
            | 20220613110903
            | 20220617202502
            | 20220704024901
            | 20220729171123
            | 20220824164532
            | 20221021055441
            | 20221025171544
            | 20221101190723
            | 20221206114142
            | 20230215074423
            | 20230330155710
            | 20230524190515
            | 20230524192812
            | 20230524194155
            | 20230531153942
            | 20230531154811
            | 20230605085710
            | 20230630145300
            | 20230702131023
            | 20230702151753
            | 20230725213448
            | 20230803082451
            | 20230803112520
            | 20230811103651
            | 20230814223300
            | 20230904134623
            | 20230907150100
            | 20231018192110
            | 20231018193209
            | 20231018193355
            | 20231018193659
            | 20231212073317
            | 20240109103012
            | 20240227191620
            | 20240304090449
            | 20240307180905
            | 20240321160706
            | 20240513123807
            | 20240522041528
            | 20240808124338
            | 20240808124339
            | 20241123160722
            | 20241205135925
            | 20250129144440
            | 20250129144813
            | 20250305074104
            | 20250819100545
            | 20250902221600
            | 20250909100506
            | 20250911163952
            | 20251007100627
            | 20251007100813
            | 20260209143308
            | 20260303144409
            | 20260325151755
            | 20260410083500
            | 20260423141611
            | 20260630070531
            | 20260630070600
            | 20260701161826
            | 20260720090737
            | 20260720113713
            | 20260803140751
            | 20260803172525
            | 20260812154114
    )
}

async fn migrate_feed_reblogs(
    connection: &mut PgConnection,
    environment: &crate::config::Env,
) -> Result<(), sqlx::Error> {
    let mut redis = connect_redis(environment).await?;
    let account_ids = sqlx::query_scalar::<_, i64>(
        "SELECT account_id FROM users WHERE account_id IS NOT NULL ORDER BY account_id",
    )
    .fetch_all(&mut *connection)
    .await?;
    for account_id in account_ids {
        let timeline_key = format!("feed:home:{account_id}");
        let reblog_key = format!("feed:home:{account_id}:reblogs");
        let items: Vec<(String, f64)> = redis
            .zrange_withscores(&timeline_key, 0, -1)
            .await
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        for (reblogged_id, score) in items {
            let reblogging_id = score as i64;
            if reblogged_id != reblogging_id.to_string() {
                let _: usize = redis
                    .zrem(&timeline_key, &reblogged_id)
                    .await
                    .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
                let _: usize = redis
                    .zadd(&timeline_key, reblogging_id, reblogging_id)
                    .await
                    .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
                let _: usize = redis
                    .zadd(&reblog_key, reblogging_id, &reblogged_id)
                    .await
                    .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
            }
        }
    }
    Ok(())
}

async fn migrate_instance_actor(
    connection: &mut PgConnection,
    environment: &crate::config::Env,
) -> Result<(), sqlx::Error> {
    let domain = crate::config::env::get(environment, "LOCAL_DOMAIN").unwrap_or_default();
    let (private_key, public_key) = crate::models::account::generate_keys_detached()
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    sqlx::query("INSERT INTO accounts (id, username, domain, actor_type, locked, private_key, public_key, created_at, updated_at) VALUES (-99, $1, NULL, 'Application', true, $2, $3, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT (id) DO NOTHING")
        .bind(domain)
        .bind(private_key)
        .bind(public_key)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

async fn migrate_unavailable_inboxes(
    connection: &mut PgConnection,
    environment: &crate::config::Env,
) -> Result<(), sqlx::Error> {
    let mut redis = connect_redis(environment).await?;
    let urls: Vec<String> = redis
        .smembers("unavailable_inboxes")
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    for url in urls {
        if let Ok(parsed) = url::Url::parse(&url) {
            if let Some(host) = parsed.host_str() {
                sqlx::query("INSERT INTO unavailable_domains (domain, created_at, updated_at) VALUES ($1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT (domain) DO NOTHING")
                    .bind(host.to_ascii_lowercase())
                    .execute(&mut *connection)
                    .await?;
            }
        }
    }
    let _: usize = redis
        .del("unavailable_inboxes")
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    let keys: Vec<String> = redis
        .keys("exhausted_deliveries:*")
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    if !keys.is_empty() {
        let _: usize = redis
            .del(keys)
            .await
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    }
    Ok(())
}

async fn reset_unique_job_digests(environment: &crate::config::Env) -> Result<(), sqlx::Error> {
    let mut redis = connect_redis(environment).await?;
    let keys: Vec<String> = redis
        .keys("uniquejobs:*")
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    if !keys.is_empty() {
        let _: usize = redis
            .del(keys)
            .await
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    }
    Ok(())
}

async fn reset_web_app_secret(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let secret = crate::vendor::secure_random::hex(64);
    sqlx::query("UPDATE oauth_applications SET secret = $1 WHERE superapp = true")
        .bind(secret)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

async fn migrate_user_settings(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let user_ids = sqlx::query_scalar::<_, i64>("SELECT id FROM users ORDER BY id")
        .fetch_all(&mut *connection)
        .await?;
    for user_id in user_ids {
        let rows = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT var, value FROM settings WHERE thing_type = 'User' AND thing_id = $1",
        )
        .bind(user_id)
        .fetch_all(&mut *connection)
        .await?;
        let mut settings = serde_json::Map::new();
        for (legacy_key, value) in rows {
            let Some(value) = value.filter(|value| !value.is_empty()) else {
                continue;
            };
            let yaml = serde_yaml::from_str::<serde_yaml::Value>(&value)
                .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
            let value = yaml_value_to_json(yaml)?;
            if value.is_null() {
                continue;
            }
            if legacy_key == "notification_emails" || legacy_key == "interactions" {
                let Some(values) = value.as_object() else {
                    continue;
                };
                for (nested_key, nested_value) in values {
                    if let Some(key) = mapped_nested_setting(&legacy_key, nested_key) {
                        settings.insert(key.to_owned(), nested_value.clone());
                    }
                }
            } else if let Some(key) = mapped_setting(&legacy_key) {
                settings.insert(key.to_owned(), value);
            }
        }
        sqlx::query("UPDATE users SET settings = $1 WHERE id = $2")
            .bind(serde_json::Value::Object(settings).to_string())
            .bind(user_id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

async fn migrate_default_quote_policy(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, settings FROM users WHERE settings IS NOT NULL",
    )
    .fetch_all(&mut *connection)
    .await?;
    for (id, raw) in rows {
        let Some(raw) = raw else { continue };
        let mut value = serde_json::from_str::<serde_json::Value>(&raw)
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let Some(settings) = value.as_object_mut() else {
            continue;
        };
        let reblog = settings
            .get("notification_emails.reblog")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        let mention = settings
            .get("notification_emails.mention")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        let quote_missing = !settings.contains_key("notification_emails.quote");
        let mut changed = false;
        if quote_missing && !reblog && !mention {
            settings.insert(
                "notification_emails.quote".to_owned(),
                serde_json::Value::Bool(false),
            );
            changed = true;
        }
        match settings
            .get("default_privacy")
            .and_then(serde_json::Value::as_str)
        {
            Some("private")
                if settings
                    .get("default_quote_policy")
                    .and_then(serde_json::Value::as_str)
                    != Some("nobody") =>
            {
                settings.insert(
                    "default_quote_policy".to_owned(),
                    serde_json::Value::String("nobody".to_owned()),
                );
                changed = true;
            }
            Some("unlisted") if !settings.contains_key("default_quote_policy") => {
                settings.insert(
                    "default_quote_policy".to_owned(),
                    serde_json::Value::String("followers".to_owned()),
                );
                changed = true;
            }
            _ => {}
        }
        if changed {
            sqlx::query("UPDATE users SET settings = $1 WHERE id = $2")
                .bind(value.to_string())
                .bind(id)
                .execute(&mut *connection)
                .await?;
        }
    }
    Ok(())
}

async fn migrate_timeline_preview_setting(
    connection: &mut PgConnection,
) -> Result<(), sqlx::Error> {
    let value = sqlx::query_scalar::<_, Option<String>>(
        "SELECT value FROM settings WHERE var = 'timeline_preview'",
    )
    .fetch_optional(&mut *connection)
    .await?
    .flatten();
    let Some(value) = value else { return Ok(()) };
    let yaml = serde_yaml::from_str::<serde_yaml::Value>(&value)
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    let public = matches!(yaml, serde_yaml::Value::Bool(true));
    let value = if public {
        "--- public\n"
    } else {
        "--- authenticated\n"
    };
    for var in [
        "local_live_feed_access",
        "remote_live_feed_access",
        "local_topic_feed_access",
        "remote_topic_feed_access",
    ] {
        sqlx::query("INSERT INTO settings (var, value, created_at, updated_at) VALUES ($1, $2, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT (var) DO UPDATE SET value = EXCLUDED.value, updated_at = EXCLUDED.updated_at")
            .bind(var)
            .bind(value)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

async fn migrate_landing_page_setting(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let value = sqlx::query_scalar::<_, Option<String>>(
        "SELECT value FROM settings WHERE var = 'trends_as_landing_page'",
    )
    .fetch_optional(&mut *connection)
    .await?
    .flatten();
    let Some(value) = value else { return Ok(()) };
    let yaml = serde_yaml::from_str::<serde_yaml::Value>(&value)
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    let value = if matches!(yaml, serde_yaml::Value::Bool(true)) {
        "--- trends\n"
    } else {
        "--- about\n"
    };
    sqlx::query("INSERT INTO settings (var, value, created_at, updated_at) VALUES ('landing_page', $1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT (var) DO UPDATE SET value = EXCLUDED.value, updated_at = EXCLUDED.updated_at")
        .bind(value)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

async fn migrate_default_theme_setting(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let value =
        sqlx::query_scalar::<_, Option<String>>("SELECT value FROM settings WHERE var = 'theme'")
            .fetch_optional(&mut *connection)
            .await?
            .flatten();
    let Some(value) = value else { return Ok(()) };
    let yaml = serde_yaml::from_str::<serde_yaml::Value>(&value)
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    let Some(theme) = yaml.as_str() else {
        return Ok(());
    };
    if ["mastodon-light", "contrast", "system"].contains(&theme) {
        sqlx::query("UPDATE settings SET value = '--- default\\n' WHERE var = 'theme'")
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

async fn migrate_user_theme(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, settings FROM users WHERE settings IS NOT NULL",
    )
    .fetch_all(&mut *connection)
    .await?;
    for (id, raw) in rows {
        let Some(raw) = raw else { continue };
        let mut value = serde_json::from_str::<serde_json::Value>(&raw)
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        let Some(settings) = value.as_object_mut() else {
            continue;
        };
        let Some(theme) = settings
            .get("theme")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
        else {
            continue;
        };
        if !["system", "default", "mastodon-light", "contrast"].contains(&theme.as_str()) {
            continue;
        }
        match theme.as_str() {
            "default" => {
                settings.insert(
                    "web.color_scheme".to_owned(),
                    serde_json::Value::String("dark".to_owned()),
                );
                settings.insert(
                    "web.contrast".to_owned(),
                    serde_json::Value::String("auto".to_owned()),
                );
            }
            "contrast" => {
                settings.insert(
                    "web.color_scheme".to_owned(),
                    serde_json::Value::String("dark".to_owned()),
                );
                settings.insert(
                    "web.contrast".to_owned(),
                    serde_json::Value::String("high".to_owned()),
                );
            }
            "mastodon-light" => {
                settings.insert(
                    "web.color_scheme".to_owned(),
                    serde_json::Value::String("light".to_owned()),
                );
                settings.insert(
                    "web.contrast".to_owned(),
                    serde_json::Value::String("auto".to_owned()),
                );
            }
            _ => {}
        }
        settings.insert(
            "theme".to_owned(),
            serde_json::Value::String("default".to_owned()),
        );
        sqlx::query("UPDATE users SET settings = $1 WHERE id = $2")
            .bind(value.to_string())
            .bind(id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

fn yaml_value_to_json(value: serde_yaml::Value) -> Result<serde_json::Value, sqlx::Error> {
    match value {
        serde_yaml::Value::Null => Ok(serde_json::Value::Null),
        serde_yaml::Value::Bool(value) => Ok(serde_json::Value::Bool(value)),
        serde_yaml::Value::Number(value) => {
            serde_json::to_value(value).map_err(|error| sqlx::Error::Protocol(error.to_string()))
        }
        serde_yaml::Value::String(value) => Ok(serde_json::Value::String(value)),
        serde_yaml::Value::Sequence(values) => values
            .into_iter()
            .map(yaml_value_to_json)
            .collect::<Result<Vec<_>, _>>()
            .map(serde_json::Value::Array),
        serde_yaml::Value::Mapping(values) => {
            let mut object = serde_json::Map::new();
            for (key, value) in values {
                let key = match key {
                    serde_yaml::Value::String(key) => key,
                    serde_yaml::Value::Tagged(tagged) => match tagged.value {
                        serde_yaml::Value::String(key) => key,
                        _ => continue,
                    },
                    _ => continue,
                };
                object.insert(key, yaml_value_to_json(value)?);
            }
            Ok(serde_json::Value::Object(object))
        }
        serde_yaml::Value::Tagged(tagged) => yaml_value_to_json(tagged.value),
    }
}

fn mapped_setting(key: &str) -> Option<&'static str> {
    match key {
        "default_privacy" => Some("default_privacy"),
        "default_sensitive" => Some("web.default_sensitive"),
        "default_language" => Some("default_language"),
        "noindex" => Some("noindex"),
        "theme" => Some("theme"),
        "trends" => Some("web.trends"),
        "unfollow_modal" => Some("web.unfollow_modal"),
        "boost_modal" => Some("web.reblog_modal"),
        "delete_modal" => Some("web.delete_modal"),
        "auto_play_gif" => Some("web.auto_play"),
        "display_media" => Some("web.display_media"),
        "expand_spoilers" => Some("web.expand_content_warnings"),
        "reduce_motion" => Some("web.reduce_motion"),
        "disable_swiping" => Some("web.disable_swiping"),
        "show_application" => Some("show_application"),
        "system_font_ui" => Some("web.use_system_font"),
        "aggregate_reblogs" => Some("aggregate_reblogs"),
        "advanced_layout" => Some("web.advanced_layout"),
        "use_blurhash" => Some("web.use_blurhash"),
        "use_pending_items" => Some("web.use_pending_items"),
        "crop_images" => Some("web.crop_images"),
        "always_send_emails" => Some("always_send_emails"),
        _ => None,
    }
}

fn mapped_nested_setting(group: &str, key: &str) -> Option<&'static str> {
    match (group, key) {
        ("notification_emails", "follow") => Some("notification_emails.follow"),
        ("notification_emails", "reblog") => Some("notification_emails.reblog"),
        ("notification_emails", "favourite") => Some("notification_emails.favourite"),
        ("notification_emails", "mention") => Some("notification_emails.mention"),
        ("notification_emails", "follow_request") => Some("notification_emails.follow_request"),
        ("notification_emails", "report") => Some("notification_emails.report"),
        ("notification_emails", "pending_account") => Some("notification_emails.pending_account"),
        ("notification_emails", "trending_tag") => Some("notification_emails.trends"),
        ("notification_emails", "appeal") => Some("notification_emails.appeal"),
        ("interactions", "must_be_follower") => Some("interactions.must_be_follower"),
        ("interactions", "must_be_following") => Some("interactions.must_be_following"),
        ("interactions", "must_be_following_dm") => Some("interactions.must_be_following_dm"),
        _ => None,
    }
}
