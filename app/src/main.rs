// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `ssh` vuelve a ejecutarnos como SSH_ASKPASS para pedir la contraseña del túnel.
    if let Ok(secret) = std::env::var("ARKA_DB_ASKPASS") {
        println!("{secret}");
        return;
    }
    arka_db_app::run();
}
