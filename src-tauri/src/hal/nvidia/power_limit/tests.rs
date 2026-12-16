use super::*;

type Setter = fn(&mut Card, u32) -> Result<(), NvmlError>;

struct Card {
    request: Option<u32>,
    deny_read: bool,
    allowed: (u32, u32),
    write: Setter,
    writes: usize,
}

impl Card {
    fn new() -> Self {
        Self {
            request: Some(95_000),
            deny_read: false,
            allowed: (5_000, 140_000),
            write: |card, value| {
                card.request = Some(value);
                Ok(())
            },
            writes: 0,
        }
    }
}

impl LimitIo for Card {
    fn requested(&self) -> Result<Option<u32>, NvmlError> {
        if self.deny_read {
            return Err(NvmlError::NoPermission);
        }
        Ok(self.request)
    }

    fn range(&self) -> Result<Option<(u32, u32)>, NvmlError> {
        Ok(valid_range(self.allowed.0, self.allowed.1))
    }

    fn set(&mut self, target: u32) -> Result<(), NvmlError> {
        self.writes += 1;
        (self.write)(self, target)
    }
}

fn change(card: &mut Card, expected: u32, target: u32, attempted: &mut bool) -> Result<u32> {
    Connection::default().set_and_readback(card, expected, target, &mut || {
        *attempted = true;
        Ok(())
    })
}

#[test]
fn budget_gpu_requires_the_request_and_an_adjustable_range() {
    for (request, range) in [
        (None, (5_000, 140_000)),
        (Some(95_000), (u32::MAX, 0)),
        (Some(95_000), (95_000, 95_000)),
    ] {
        let mut card = Card {
            request,
            allowed: range,
            ..Card::new()
        };
        let connection = Connection::default();
        let control = connection.power_control(&card).unwrap();
        let status = connection.limit_read(control, None, None);
        assert!(status.issue.is_some());
        assert!(!status.access_denied);
        let mut attempted = false;
        assert!(change(&mut card, 95_000, 85_000, &mut attempted).is_err());
        assert!(!attempted);
        assert_eq!(card.writes, 0);
    }
}

#[test]
fn budget_gpu_read_denial_preserves_available_range_and_permission_status() {
    let card = Card {
        deny_read: true,
        ..Card::new()
    };
    let control = Connection::default().power_control(&card).unwrap();
    assert!(control.access_denied);
    assert_eq!(control.requested, None);
    assert_eq!(control.range, Some((5_000, 140_000)));
    assert!(control.issue.unwrap().contains("没有权限"));
}

#[test]
fn budget_gpu_checks_both_request_and_range_before_writing_and_verifies_in_milliwatts() {
    let mut card = Card::new();
    let refusal = Connection::default()
        .set_and_readback(&mut card, 95_000, 85_000, &mut || bail!("供电已变化"));
    assert!(refusal.is_err());
    let mut attempted = false;
    assert!(change(&mut card, 96_000, 95_000, &mut attempted).is_err());
    assert!(change(&mut card, 95_000, 145_000, &mut attempted).is_err());
    change(&mut card, 95_000, 95_000, &mut attempted).unwrap();
    assert!(!attempted);
    assert_eq!(card.writes, 0);
    change(&mut card, 95_000, 85_250, &mut attempted).unwrap();
    assert!(attempted);
    assert_eq!(card.request, Some(85_250));
    change(&mut card, 85_250, 95_000, &mut attempted).unwrap();
    assert_eq!(card.request, Some(95_000));
    assert_eq!(card.writes, 2);
}

#[test]
fn budget_gpu_distinguishes_denied_or_unverified_writes_from_stale_preflight() {
    let mut card = Card::new();
    card.write = |_, _| Err(NvmlError::NoPermission);
    let mut attempted = false;
    let error = change(&mut card, 95_000, 85_000, &mut attempted).unwrap_err();
    assert!(attempted && error.to_string().contains("管理员"));
    card.write = |card, _| {
        card.deny_read = true;
        Ok(())
    };
    let error = change(&mut card, 95_000, 85_000, &mut attempted).unwrap_err();
    assert!(error.to_string().contains("回读失败"));
    assert_eq!(card.request, Some(95_000));
}

#[test]
fn budget_gpu_returns_a_mismatched_readback_and_allows_restoring_an_in_range_target() {
    let mut card = Card::new();
    card.write = |card, _| {
        card.request = Some(145_000);
        Ok(())
    };
    let mut attempted = false;
    assert_eq!(
        change(&mut card, 95_000, 85_000, &mut attempted).unwrap(),
        145_000
    );
    assert!(attempted);
    card.write = Card::new().write;
    assert_eq!(
        change(&mut card, 145_000, 95_000, &mut attempted).unwrap(),
        95_000
    );
    assert_eq!(card.writes, 2);
}

#[test]
fn budget_gpu_uses_equivalent_fields_only_when_a_query_is_unimplemented_or_empty() {
    assert_eq!(
        value_or_field(Ok(Some(115_000)), || panic!()).unwrap(),
        Some(115_000)
    );
    assert_eq!(
        value_or_field(Err(NvmlError::NotSupported), || Ok(Some(80_000))).unwrap(),
        Some(80_000)
    );
    assert_eq!(
        value_or_field(Ok(None), || Ok(Some(70_000))).unwrap(),
        Some(70_000)
    );
    for error in [
        NvmlError::NoPermission,
        NvmlError::GpuLost,
        NvmlError::Timeout,
    ] {
        assert!(value_or_field::<u32>(Err(error), || panic!()).is_err());
    }
}

#[test]
fn budget_gpu_remembers_only_a_missing_setter_for_the_current_connection_and_keeps_readings() {
    let failures: [Setter; 3] = [
        |_, _| Err(NvmlError::NotSupported),
        |_, _| Err(NvmlError::FunctionNotFound),
        |_, _| {
            Err(NvmlError::FailedToLoadSymbol(
                "nvmlDeviceSetPowerManagementLimit".into(),
            ))
        },
    ];
    for write in failures {
        let mut card = Card {
            write,
            ..Card::new()
        };
        let mut connection = Connection::new("GPU-A".into());
        let error = connection
            .set_and_readback(&mut card, 95_000, 85_000, &mut || Ok(()))
            .unwrap_err();
        assert!(error.downcast_ref().is_some_and(unsupported));
        let control = connection.power_control(&card).unwrap();
        let read = connection.limit_read(control, Some("RTX".into()), Some(90_000));
        assert_eq!(read.issue.as_deref(), Some(WRITE_UNSUPPORTED));
        assert!(!read.access_denied);
        assert_eq!(
            read.gpu,
            GpuPowerLimit {
                id: "GPU-A".into(),
                name: "RTX".into(),
                requested_mw: Some(95_000),
                min_mw: Some(5_000),
                max_mw: Some(140_000),
                enforced_mw: Some(90_000),
            }
        );
        let refused = connection.set_and_readback(&mut card, 95_000, 85_000, &mut || {
            panic!("unsupported setter retried")
        });
        assert!(refused.is_err());
        assert_eq!(card.writes, 1);
        let mut reconnected = Connection::new("GPU-A".into());
        assert!(reconnected.power_control(&card).unwrap().issue.is_none());
        card.write = Card::new().write;
        reconnected
            .set_and_readback(&mut card, 95_000, 85_000, &mut || Ok(()))
            .unwrap();
        assert_eq!(card.request, Some(85_000));
    }
    let retryable: [Setter; 3] = [
        |_, _| Err(NvmlError::NoPermission),
        |_, _| Err(NvmlError::InvalidArg),
        |_, _| Err(NvmlError::Timeout),
    ];
    for write in retryable {
        let mut connection = Connection::default();
        let mut card = Card {
            write,
            ..Card::new()
        };
        assert!(
            connection
                .set_and_readback(&mut card, 95_000, 85_000, &mut || Ok(()))
                .is_err()
        );
        assert!(connection.power_control(&card).unwrap().issue.is_none());
    }
}
