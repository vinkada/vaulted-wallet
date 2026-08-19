use tauri::PhysicalPosition;

#[tauri::command]
pub(crate) fn generate_qr_svg(data: String) -> Result<String, String> {
    if data.is_empty() {
        return Err("empty data".to_owned());
    }
    if data.len() > 512 {
        return Err("data too long".to_owned());
    }
    let code = qrcode::QrCode::new(data.as_bytes()).map_err(|err| err.to_string())?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(150, 150)
        .quiet_zone(true)
        .dark_color(qrcode::render::svg::Color("#000000"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build();
    Ok(svg)
}

pub(crate) fn position_window_bottom_right(
    window: &tauri::WebviewWindow,
) -> Result<(), tauri::Error> {
    let monitor = window
        .current_monitor()?
        .or_else(|| window.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let monitor_position = monitor.position();
        let monitor_size = monitor.size();
        let window_size = window.outer_size()?;
        let x = monitor_position.x + monitor_size.width as i32 - window_size.width as i32 - 16;
        let y = monitor_position.y + monitor_size.height as i32 - window_size.height as i32 - 48;
        window.set_position(PhysicalPosition::new(x, y))?;
    }
    Ok(())
}
