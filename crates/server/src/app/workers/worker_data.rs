use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Cow<'static, str>),
    Null,
}

impl Value {
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Bool(value) => serde_json::Value::Bool(*value),
            Value::Int(value) => serde_json::Value::from(*value),
            Value::Float(value) => serde_json::Value::from(*value),
            Value::String(value) => serde_json::Value::String(value.to_string()),
            Value::Null => serde_json::Value::Null,
        }
    }
}

pub type WorkerOptions = (&'static str, &'static [(&'static str, Value)]);

static OPTIONS_0: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(604800_i64)),
];

static OPTIONS_1: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_2: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("dead", Value::Bool(false)),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_3: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_4: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_5: &[(&str, Value)] = &[
    ("retry", Value::Int(16_i64)),
    ("queue", Value::String(Cow::Borrowed("push"))),
    ("dead", Value::Bool(false)),
];

static OPTIONS_6: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("push"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
];

static OPTIONS_7: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_8: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_9: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_10: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_11: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
];

static OPTIONS_12: &[(&str, Value)] = &[
    ("retry", Value::Int(8_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("dead", Value::Bool(false)),
];

static OPTIONS_13: &[(&str, Value)] = &[
    ("retry", Value::Int(16_i64)),
    ("queue", Value::String(Cow::Borrowed("push"))),
    ("dead", Value::Bool(false)),
];

static OPTIONS_14: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_15: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_16: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_17: &[(&str, Value)] = &[
    ("retry", Value::Int(8_i64)),
    ("queue", Value::String(Cow::Borrowed("ingress"))),
    ("backtrace", Value::Bool(true)),
];

static OPTIONS_18: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("dead", Value::Bool(false)),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_19: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_20: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_21: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_22: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_23: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_24: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_25: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_26: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("push"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_27: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_28: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_29: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(604800_i64)),
];

static OPTIONS_30: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_31: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_32: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(604800_i64)),
];

static OPTIONS_33: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(604800_i64)),
];

static OPTIONS_34: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_35: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_36: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_37: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_38: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_39: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("backtrace", Value::Bool(true)),
    ("dead", Value::Bool(false)),
];

static OPTIONS_40: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_41: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_42: &[(&str, Value)] = &[
    ("retry", Value::Bool(false)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_43: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_44: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_45: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_46: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_47: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_48: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_49: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_50: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_51: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_52: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_53: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_54: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_55: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("fasp"))),
];

static OPTIONS_56: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_57: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_58: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_59: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_60: &[(&str, Value)] = &[
    ("retry", Value::Int(6_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("dead", Value::Bool(false)),
];

static OPTIONS_61: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_62: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_63: &[(&str, Value)] = &[
    ("retry", Value::Int(7_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_64: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_65: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_66: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executing"))),
    ("lock_args_method", Value::Int(1_i64)),
];

static OPTIONS_67: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_68: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executing"))),
];

static OPTIONS_69: &[(&str, Value)] = &[
    ("retry", Value::Int(1_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("dead", Value::Bool(false)),
];

static OPTIONS_70: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_71: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_72: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(3600_i64)),
];

static OPTIONS_73: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_74: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_75: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_76: &[(&str, Value)] = &[
    ("retry", Value::Int(7_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_77: &[(&str, Value)] = &[
    ("retry", Value::Int(7_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_78: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_79: &[(&str, Value)] = &[
    ("retry", Value::Bool(false)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_80: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
];

static OPTIONS_81: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_82: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_83: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_84: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_85: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_86: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_87: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_88: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_89: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_90: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_91: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(1800_i64)),
];

static OPTIONS_92: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_93: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_94: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(21600_i64)),
];

static OPTIONS_95: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_96: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_97: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_98: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(3600_i64)),
];

static OPTIONS_99: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_100: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(3600_i64)),
];

static OPTIONS_101: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(3600_i64)),
];

static OPTIONS_102: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_103: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(1800_i64)),
];

static OPTIONS_104: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_105: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_106: &[(&str, Value)] = &[
    ("retry", Value::Int(0_i64)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(86400_i64)),
];

static OPTIONS_107: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_108: &[(&str, Value)] = &[
    ("retry", Value::Int(7_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_109: &[(&str, Value)] = &[
    ("retry", Value::Int(3_i64)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_110: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_111: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_112: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_113: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_114: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("pull"))),
];

static OPTIONS_115: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_116: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("ingress"))),
    ("lock", Value::String(Cow::Borrowed("until_executing"))),
];

static OPTIONS_117: &[(&str, Value)] = &[
    ("retry", Value::Bool(true)),
    ("queue", Value::String(Cow::Borrowed("default"))),
];

static OPTIONS_118: &[(&str, Value)] = &[
    ("retry", Value::Bool(false)),
    ("queue", Value::String(Cow::Borrowed("default"))),
    ("lock", Value::String(Cow::Borrowed("until_executed"))),
    ("lock_ttl", Value::Int(3600_i64)),
];

static OPTIONS_119: &[(&str, Value)] = &[
    ("retry", Value::Int(5_i64)),
    ("queue", Value::String(Cow::Borrowed("push"))),
];

static OPTIONS_120: &[(&str, Value)] = &[
    ("retry", Value::Int(16_i64)),
    ("queue", Value::String(Cow::Borrowed("push"))),
    ("dead", Value::Bool(false)),
];

pub static WORKERS: &[WorkerOptions] = &[
    ("AccountDeletionWorker", OPTIONS_0),
    ("AccountMergingWorker", OPTIONS_1),
    ("AccountRefreshWorker", OPTIONS_2),
    ("ActivityPub::AccountRawDistributionWorker", OPTIONS_3),
    ("ActivityPub::CollectionRawDistributionWorker", OPTIONS_4),
    ("ActivityPub::DeliveryWorker", OPTIONS_5),
    ("ActivityPub::DistributePollUpdateWorker", OPTIONS_6),
    ("ActivityPub::DistributionWorker", OPTIONS_7),
    ("ActivityPub::FeatureRequestWorker", OPTIONS_8),
    ("ActivityPub::FetchAllRepliesWorker", OPTIONS_9),
    ("ActivityPub::FetchRepliesWorker", OPTIONS_10),
    ("ActivityPub::FollowersSynchronizationWorker", OPTIONS_11),
    ("ActivityPub::LowPriorityDeliveryWorker", OPTIONS_12),
    ("ActivityPub::MigratedFollowDeliveryWorker", OPTIONS_13),
    ("ActivityPub::MoveDistributionWorker", OPTIONS_14),
    ("ActivityPub::PostUpgradeWorker", OPTIONS_15),
    ("ActivityPub::ProcessFeaturedItemWorker", OPTIONS_16),
    ("ActivityPub::ProcessingWorker", OPTIONS_17),
    ("ActivityPub::QuoteRefreshWorker", OPTIONS_18),
    ("ActivityPub::QuoteRequestWorker", OPTIONS_19),
    ("ActivityPub::RawDistributionWorker", OPTIONS_20),
    ("ActivityPub::RefetchAndVerifyQuoteWorker", OPTIONS_21),
    ("ActivityPub::StatusUpdateDistributionWorker", OPTIONS_22),
    (
        "ActivityPub::SynchronizeFeaturedCollectionWorker",
        OPTIONS_23,
    ),
    (
        "ActivityPub::SynchronizeFeaturedCollectionsCollectionWorker",
        OPTIONS_24,
    ),
    (
        "ActivityPub::SynchronizeFeaturedTagsCollectionWorker",
        OPTIONS_25,
    ),
    ("ActivityPub::UpdateDistributionWorker", OPTIONS_26),
    ("ActivityPub::VerifyFeaturedItemWorker", OPTIONS_27),
    ("AddToPublicStatusesIndexWorker", OPTIONS_28),
    ("Admin::AccountDeletionWorker", OPTIONS_29),
    (
        "Admin::DistributeAnnouncementNotificationWorker",
        OPTIONS_30,
    ),
    (
        "Admin::DistributeTermsOfServiceNotificationWorker",
        OPTIONS_31,
    ),
    ("Admin::DomainPurgeWorker", OPTIONS_32),
    ("Admin::EmailSubscriptionsPurgeWorker", OPTIONS_33),
    ("Admin::SuspensionWorker", OPTIONS_34),
    ("Admin::UnsuspensionWorker", OPTIONS_35),
    ("AfterAccountDomainBlockWorker", OPTIONS_36),
    ("AfterUnallowDomainWorker", OPTIONS_37),
    ("AuthorizeFollowWorker", OPTIONS_38),
    ("BackupWorker", OPTIONS_39),
    ("BlockWorker", OPTIONS_40),
    ("BootstrapTimelineWorker", OPTIONS_41),
    ("BulkImportWorker", OPTIONS_42),
    ("CacheBusterWorker", OPTIONS_43),
    ("DeleteMuteWorker", OPTIONS_44),
    ("DistributionWorker", OPTIONS_45),
    ("DomainBlockWorker", OPTIONS_46),
    ("DomainClearMediaWorker", OPTIONS_47),
    ("EmailDistributionWorker", OPTIONS_48),
    ("Fasp::AccountSearchWorker", OPTIONS_49),
    ("Fasp::AnnounceAccountLifecycleEventWorker", OPTIONS_50),
    ("Fasp::AnnounceContentLifecycleEventWorker", OPTIONS_51),
    ("Fasp::AnnounceTrendWorker", OPTIONS_52),
    ("Fasp::BackfillWorker", OPTIONS_53),
    ("Fasp::BaseWorker", OPTIONS_54),
    ("Fasp::FollowRecommendationWorker", OPTIONS_55),
    ("FeedInsertWorker", OPTIONS_56),
    ("FetchReplyWorker", OPTIONS_57),
    ("FilteredNotificationCleanupWorker", OPTIONS_58),
    ("GenerateAnnualReportWorker", OPTIONS_59),
    ("Import::RowWorker", OPTIONS_60),
    ("LinkCrawlWorker", OPTIONS_61),
    ("LocalNotificationWorker", OPTIONS_62),
    ("MentionResolveWorker", OPTIONS_63),
    ("MergeWorker", OPTIONS_64),
    ("MoveWorker", OPTIONS_65),
    ("MultiMergeIntoOwnHomeWorker", OPTIONS_66),
    ("MuteWorker", OPTIONS_67),
    ("PollExpirationNotifyWorker", OPTIONS_68),
    ("PostProcessMediaWorker", OPTIONS_69),
    ("PublishAnnouncementReactionWorker", OPTIONS_70),
    ("PublishScheduledAnnouncementWorker", OPTIONS_71),
    ("PublishScheduledStatusWorker", OPTIONS_72),
    ("PurgeCustomEmojiWorker", OPTIONS_73),
    ("PushConversationWorker", OPTIONS_74),
    ("PushUpdateWorker", OPTIONS_75),
    ("RedownloadAvatarWorker", OPTIONS_76),
    ("RedownloadHeaderWorker", OPTIONS_77),
    ("RedownloadMediaWorker", OPTIONS_78),
    ("RefollowWorker", OPTIONS_79),
    ("RegenerationWorker", OPTIONS_80),
    ("RemoteAccountRefreshWorker", OPTIONS_81),
    ("RemovalWorker", OPTIONS_82),
    ("RemoveFeaturedTagWorker", OPTIONS_83),
    ("RemoveFromPublicStatusesIndexWorker", OPTIONS_84),
    ("ResolveAccountWorker", OPTIONS_85),
    ("Scheduler::AccountsStatusesCleanupScheduler", OPTIONS_86),
    ("Scheduler::AutoCloseRegistrationsScheduler", OPTIONS_87),
    ("Scheduler::CollectionItemCleanupScheduler", OPTIONS_88),
    (
        "Scheduler::Fasp::FollowRecommendationCleanupScheduler",
        OPTIONS_89,
    ),
    ("Scheduler::FollowRecommendationsScheduler", OPTIONS_90),
    ("Scheduler::IndexingScheduler", OPTIONS_91),
    ("Scheduler::InstanceRefreshScheduler", OPTIONS_92),
    ("Scheduler::IpCleanupScheduler", OPTIONS_93),
    (
        "Scheduler::ModerationListSynchronizationScheduler",
        OPTIONS_94,
    ),
    (
        "Scheduler::PendingAccountsNotificationScheduler",
        OPTIONS_95,
    ),
    ("Scheduler::PgheroScheduler", OPTIONS_96),
    ("Scheduler::RepairRemoteCollectionsScheduler", OPTIONS_97),
    ("Scheduler::ScheduledStatusesScheduler", OPTIONS_98),
    ("Scheduler::SelfDestructScheduler", OPTIONS_99),
    ("Scheduler::ServerChecksScheduler", OPTIONS_100),
    ("Scheduler::SoftwareUpdateCheckScheduler", OPTIONS_101),
    ("Scheduler::SuspendedUserCleanupScheduler", OPTIONS_102),
    ("Scheduler::Trends::RefreshScheduler", OPTIONS_103),
    (
        "Scheduler::Trends::ReviewNotificationsScheduler",
        OPTIONS_104,
    ),
    ("Scheduler::UserCleanupScheduler", OPTIONS_105),
    ("Scheduler::VacuumScheduler", OPTIONS_106),
    ("TagUnmergeWorker", OPTIONS_107),
    ("TaggedCollectionResolveWorker", OPTIONS_108),
    ("ThreadResolveWorker", OPTIONS_109),
    ("TriggerWebhookWorker", OPTIONS_110),
    ("UnfavouriteWorker", OPTIONS_111),
    ("UnfilterNotificationsWorker", OPTIONS_112),
    ("UnfollowFollowWorker", OPTIONS_113),
    ("UnmergeWorker", OPTIONS_114),
    ("UnpublishAnnouncementWorker", OPTIONS_115),
    ("UpdateAccountReachWorker", OPTIONS_116),
    ("UpdateLinkCardAttributionWorker", OPTIONS_117),
    ("VerifyAccountLinksWorker", OPTIONS_118),
    ("Web::PushNotificationWorker", OPTIONS_119),
    ("Webhooks::DeliveryWorker", OPTIONS_120),
];
