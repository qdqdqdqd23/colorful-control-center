use super::*;

fn read_pair(io: &impl RpmIo, query: u8) -> Result<Pair> {
    let mut request = [0; 256];
    request[0] = query;
    Pair::read(query, &io.exchange(&request)?).map_err(anyhow::Error::msg)
}

fn write_verified(io: &impl RpmIo, pair: &Pair) -> Result<()> {
    io.exchange(&pair.write_packet())?;
    anyhow::ensure!(
        read_pair(io, pair.query)? == *pair,
        "RPM 表 {} 回读不一致",
        pair.query
    );
    Ok(())
}

pub(super) fn restore_pairs(io: &impl RpmIo, pairs: &[Pair]) -> Result<()> {
    let mut errors = Vec::new();
    for pair in pairs {
        if !read_pair(io, pair.query).is_ok_and(|current| current == *pair)
            && let Err(error) = write_verified(io, pair)
        {
            errors.push(format!("恢复表 {}：{error:#}", pair.query));
        }
    }
    anyhow::ensure!(errors.is_empty(), "{}", errors.join("；"));
    Ok(())
}

fn restore(
    io: &impl RpmIo,
    before: &Snapshot,
    touched: &[u8],
    original_fields: &[Patch],
) -> Result<()> {
    anyhow::ensure!(
        read_byte(io, 1, 1)? == before.power_mode,
        "原电源预设已退出，无法恢复该预设的 RPM 表"
    );
    let restore_mode = !original_fields.is_empty();
    let mode = restore_mode
        .then(|| io.restore_mode(before.mode))
        .transpose();
    let pairs = before
        .pairs
        .iter()
        .filter(|p| restore_mode || touched.contains(&p.query))
        .cloned()
        .collect::<Vec<_>>();
    let tables = restore_pairs(io, &pairs);
    let saved = restore_mode
        .then(|| settings::write_verified(io, 4, original_fields, None))
        .transpose();
    let errors = [
        mode.err().map(|e| format!("{e:#}")),
        tables.err().map(|e| format!("{e:#}")),
        saved.err(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    anyhow::ensure!(errors.is_empty(), "{}", errors.join("；"));
    Ok(())
}

fn check_custom(io: &impl RpmIo, power_mode: u8) -> Result<()> {
    anyhow::ensure!(
        read_byte(io, 1, 1)? == power_mode,
        "RPM 目标电源预设已变化，请重新读取"
    );
    require_custom_mode(decode_oem_fan_mode(io.fan_info()?[14]).map_err(anyhow::Error::msg)?)
}

pub(super) fn apply(
    io: &impl RpmIo,
    before: &Snapshot,
    wanted: &Curves,
    select_custom: bool,
) -> Result<()> {
    anyhow::ensure!(
        read_byte(io, 1, 1)? == before.power_mode
            && decode_oem_fan_mode(io.fan_info()?[14]).map_err(anyhow::Error::msg)? == before.mode,
        "RPM 目标电源预设或档位已变化，请重新读取"
    );
    let targets = prepare(before, wanted)?;
    if !select_custom {
        require_custom_mode(before.mode)?;
    }
    let mut original_fields = Vec::new();
    let target_fields = if select_custom {
        let slot = crate::fanctl::saved::mode_slot(before.power_mode)?;
        let fields = crate::fanctl::saved::mode_at_slot(Some(slot), FAN_MODE_CUSTOM);
        for field in &fields {
            original_fields.push(Patch::new(field.offset, [read_byte(io, 4, field.offset)?]));
        }
        fields
    } else {
        Vec::new()
    };
    let mut touched = Vec::new();
    let result = (|| -> Result<()> {
        let targets = if select_custom {
            io.set_mode(FAN_MODE_CUSTOM)?;
            let loaded = capture(io)?;
            require_custom_mode(loaded.mode)?;
            anyhow::ensure!(
                loaded.power_mode == before.power_mode && loaded.bitmap == before.bitmap,
                "切档后电源预设或风扇通道已变化"
            );
            prepare(&loaded, wanted)?
        } else {
            targets
        };
        for pair in targets {
            check_custom(io, before.power_mode)?;
            touched.push(pair.query);
            write_verified(io, &pair)?;
        }
        if select_custom {
            check_custom(io, before.power_mode)?;
            settings::write_verified(io, 4, &target_fields, None).map_err(anyhow::Error::msg)?;
        }
        check_custom(io, before.power_mode)
    })();
    if let Err(error) = result {
        if let Err(recovery) = restore(io, before, &touched, &original_fields) {
            bail!("{error:#}；RPM 风扇设置恢复失败：{recovery:#}");
        }
        bail!("{error:#}；已恢复写入前的 RPM 风扇设置");
    }
    Ok(())
}
