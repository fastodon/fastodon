use std::net::IpAddr;

use crate::vendor::cidr::Cidr;

pub const IPV6_TOLERANCE_MASK: u8 = 64;
pub const IPV4_TOLERANCE_MASK: u8 = 16;

pub fn masked_ip(remote_ip: &str) -> Option<String> {
    let address: IpAddr = remote_ip.parse().ok()?;
    let prefix = match address {
        IpAddr::V6(_) => IPV6_TOLERANCE_MASK,
        IpAddr::V4(_) => IPV4_TOLERANCE_MASK,
    };
    let cidr = Cidr::new(address, prefix);
    Some(format!("{}/{}", cidr.network(), cidr.prefix()))
}

#[derive(Debug, Clone, Copy)]
pub struct Signals {
    pub otp_required_for_login: bool,
    pub freshly_signed_up: bool,
    pub previously_seen_ip: bool,
}

pub fn suspicious(signals: Signals) -> bool {
    !signals.otp_required_for_login && !signals.freshly_signed_up && !signals.previously_seen_ip
}

pub async fn suspicious_for_user(
    pool: &sqlx::PgPool,
    user_id: i64,
    remote_ip: &str,
) -> crate::error::AppResult<bool> {
    let (otp_required, current_sign_in_at): (bool, Option<chrono::NaiveDateTime>) =
        sqlx::query_as("SELECT otp_required_for_login,current_sign_in_at FROM users WHERE id=$1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;

    if otp_required || current_sign_in_at.is_none() {
        return Ok(false);
    }
    let masked = masked_ip(remote_ip)
        .ok_or_else(|| crate::error::AppError::Validation("IP address is invalid".to_owned()))?;
    let previously_seen =
        !crate::models::user_ip::UserIp::user_contained_by(pool, user_id, &masked)
            .await?
            .is_empty();

    Ok(!previously_seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_ipv4_to_16() {
        assert_eq!(masked_ip("192.168.1.5").as_deref(), Some("192.168.0.0/16"));
        assert_eq!(masked_ip("8.8.8.8").as_deref(), Some("8.8.0.0/16"));
    }

    #[test]
    fn masks_ipv6_to_64() {
        assert_eq!(masked_ip("2001:db8::1").as_deref(), Some("2001:db8::/64"));
        assert_eq!(masked_ip("::ffff:192.168.1.5").as_deref(), Some("::/64"));
    }

    #[test]
    fn invalid_address_is_none() {
        for bad in ["", "010.0.0.1", "192.168.1", "not-an-ip", "1.2.3.4 "] {
            assert_eq!(masked_ip(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn suspicious_truth_table() {
        for otp in [false, true] {
            for fresh in [false, true] {
                for seen in [false, true] {
                    let s = Signals {
                        otp_required_for_login: otp,
                        freshly_signed_up: fresh,
                        previously_seen_ip: seen,
                    };
                    assert_eq!(suspicious(s), !otp && !fresh && !seen, "{s:?}");
                }
            }
        }
    }
}
