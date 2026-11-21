use hackstem_core::ScheduledAlert;

/// Schedule pre-armed offline alerts with iOS `UNUserNotificationCenter` (`UNCalendarNotificationTrigger`).
/// Revokes previous scheduled identifiers first so refreshed forecasts never leave stale alerts.
#[cfg(target_os = "ios")]
pub fn sync_scheduled_alerts(
    previous_ids: &[String],
    alerts: &[ScheduledAlert],
    timezone_name: &str,
) -> Result<usize, String> {
    use chrono::{Datelike, Timelike};
    use objc2_foundation::{NSArray, NSDateComponents, NSString, NSTimeZone};
    use objc2_user_notifications::{
        UNCalendarNotificationTrigger, UNMutableNotificationContent, UNNotificationRequest,
        UNNotificationSound, UNUserNotificationCenter,
    };

    let center = UNUserNotificationCenter::currentNotificationCenter();
    if !previous_ids.is_empty() {
        let old_ns: Vec<_> = previous_ids
            .iter()
            .map(|id| NSString::from_str(id))
            .collect();
        center.removePendingNotificationRequestsWithIdentifiers(&NSArray::from_retained_slice(
            &old_ns,
        ));
    }

    let tz = NSTimeZone::timeZoneWithName(&NSString::from_str(timezone_name));
    let mut scheduled = 0_usize;
    for alert in alerts {
        let components = NSDateComponents::new();
        components.setYear(alert.trigger_at.year() as isize);
        components.setMonth(alert.trigger_at.month() as isize);
        components.setDay(alert.trigger_at.day() as isize);
        components.setHour(alert.trigger_at.hour() as isize);
        components.setMinute(alert.trigger_at.minute() as isize);
        components.setSecond(0);
        if let Some(zone) = &tz {
            components.setTimeZone(Some(zone));
        }
        let trigger = UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(
            &components,
            false,
        );
        if trigger.nextTriggerDate().is_none() {
            continue;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&alert.headline));
        content.setBody(&NSString::from_str(&alert.detail));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&alert.id),
            &content,
            Some(&trigger),
        );
        center.addNotificationRequest_withCompletionHandler(&request, None);
        scheduled += 1;
    }
    Ok(scheduled)
}

/// Pre-arm one daily briefing notification for each supplied forecast date.
#[cfg(target_os = "ios")]
pub fn sync_daily_briefing_notifications(
    previous_ids: &[String],
    briefings: &[hackstem_core::DailyBriefing],
    timezone_name: &str,
) -> Result<usize, String> {
    use chrono::Datelike;
    use objc2_foundation::{NSArray, NSDateComponents, NSString, NSTimeZone};
    use objc2_user_notifications::{
        UNCalendarNotificationTrigger, UNMutableNotificationContent, UNNotificationRequest,
        UNNotificationSound, UNUserNotificationCenter,
    };

    let center = UNUserNotificationCenter::currentNotificationCenter();
    if !previous_ids.is_empty() {
        let old_ns: Vec<_> = previous_ids
            .iter()
            .map(|id| NSString::from_str(id))
            .collect();
        center.removePendingNotificationRequestsWithIdentifiers(&NSArray::from_retained_slice(
            &old_ns,
        ));
    }

    let tz = NSTimeZone::timeZoneWithName(&NSString::from_str(timezone_name));
    let mut scheduled = 0_usize;
    for briefing in briefings {
        let components = NSDateComponents::new();
        components.setYear(briefing.date.year() as isize);
        components.setMonth(briefing.date.month() as isize);
        components.setDay(briefing.date.day() as isize);
        components.setHour(6);
        components.setMinute(0);
        components.setSecond(0);
        if let Some(zone) = &tz {
            components.setTimeZone(Some(zone));
        }
        let trigger = UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(
            &components,
            false,
        );
        if trigger.nextTriggerDate().is_none() {
            continue;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&briefing.headline));
        content.setBody(&NSString::from_str(&format!(
            "{} {}",
            briefing.summary, briefing.action_hint
        )));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&briefing.id),
            &content,
            Some(&trigger),
        );
        center.addNotificationRequest_withCompletionHandler(&request, None);
        scheduled += 1;
    }
    Ok(scheduled)
}

#[cfg(not(target_os = "ios"))]
pub fn sync_scheduled_alerts(
    _previous_ids: &[String],
    _alerts: &[ScheduledAlert],
    _timezone_name: &str,
) -> Result<usize, String> {
    Ok(0)
}

#[cfg(not(target_os = "ios"))]
pub fn sync_daily_briefing_notifications(
    _previous_ids: &[String],
    _briefings: &[hackstem_core::DailyBriefing],
    _timezone_name: &str,
) -> Result<usize, String> {
    Ok(0)
}
