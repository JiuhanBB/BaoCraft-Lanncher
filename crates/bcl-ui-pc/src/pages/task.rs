//! 任务页 —— 对应 PCL 的下载安装进度页（`PageDownloadInstall`）。
//!
//! 所有下载 / 安装 / 补全文件都排进这里的队列：同一时刻只跑一项，
//! 其余保持「排队中」。结束的任务留在列表里，直到用户移除。

use crate::app::{App, Page};
use crate::theme::{self, Palette};
use crate::widgets;
use bcl_kernel::util;
use egui::{Align, Layout, RichText};

pub fn show(app: &mut App, ui: &mut egui::Ui, p: Palette) {
    widgets::page_title(
        ui,
        p,
        "任务",
        "下载与安装队列依次执行，切到其他页面不会中断",
    );
    widgets::v_gap(ui);

    if app.tasks.is_empty() {
        widgets::card(ui, p, |ui| {
            widgets::empty_state_icon(ui, p, theme::Icon::Tasks, "当前没有下载任务");
            ui.add_space(theme::SPACE_4);
            let mut open_download = false;
            ui.vertical_centered(|ui| {
                if widgets::primary_button(ui, p, "去下载页").clicked() {
                    open_download = true;
                }
            });
            ui.add_space(theme::SPACE_16);
            if open_download {
                app.page = Page::Download;
            }
        });
        return;
    }

    let mut cancel: Option<usize> = None;
    let mut retry: Option<usize> = None;
    let mut clear_done = false;
    let mut open_download = false;

    // 整体进度：各项进度求平均，已结束的按 100% 计
    let total = app.tasks.len();
    let done = app.tasks.iter().filter(|j| j.result.is_some()).count();
    let failed = app
        .tasks
        .iter()
        .filter(|j| matches!(&j.result, Some(Err(e)) if e != "已取消"))
        .count();
    let overall = app
        .tasks
        .iter()
        .map(|j| j.task.progress().clamp(0.0, 1.0))
        .sum::<f64>()
        / total as f64;

    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("总进度")
                    .size(theme::FONT_CAPTION)
                    .strong()
                    .color(p.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut text = format!("已完成 {done} / {total}");
                if failed > 0 {
                    text.push_str(&format!(" · 失败 {failed}"));
                }
                ui.label(
                    RichText::new(text)
                        .size(theme::FONT_CAPTION)
                        .color(p.text_dim),
                );
            });
        });
        ui.add_space(theme::SPACE_8);
        widgets::progress_bar(ui, p, overall as f32, 6.0);
    });
    widgets::v_gap(ui);

    let page_bg = app.page_bg(p);
    widgets::page_scroll(ui, page_bg, |ui| {
        for i in 0..app.tasks.len() {
            let job = &app.tasks[i];
            let progress = job.task.progress().clamp(0.0, 1.0);
            let queued = job.is_queued() && job.result.is_none();
            let running = job.result.is_none() && !queued;

            // 以任务自己的结果为准：任务体总是 `Ok` 收尾，只看 LoadState 会把失败画成已完成
            let (label, color) = match &job.result {
                Some(Ok(_)) => ("已完成", p.success),
                Some(Err(e)) if e == "已取消" => ("已取消", p.warning),
                Some(Err(_)) => ("失败", p.danger),
                None if queued => ("排队中", p.text_dim),
                None => ("进行中", p.primary),
            };

            widgets::card(ui, p, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&job.title)
                            .size(theme::FONT_SECTION)
                            .strong()
                            .color(p.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::chip(ui, p, label, color);
                    });
                });
                ui.add_space(theme::SPACE_8);

                widgets::progress_bar(ui, p, progress as f32, 8.0);
                ui.add_space(theme::SPACE_8);

                ui.horizontal(|ui| {
                    let msg = job.task.message();
                    let msg = if msg.is_empty() {
                        if job.result.is_some() {
                            "任务已结束".to_string()
                        } else if queued {
                            "等待前面的任务结束…".to_string()
                        } else {
                            "准备中…".to_string()
                        }
                    } else {
                        util::truncate(&msg, 70)
                    };
                    ui.label(
                        RichText::new(msg)
                            .size(theme::FONT_CAPTION)
                            .color(p.text_dim),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.0}%", progress * 100.0))
                                .size(theme::FONT_CAPTION)
                                .strong()
                                .color(color),
                        );
                    });
                });

                // 只有正在跑的那一项有实时速度可言
                if running {
                    ui.add_space(theme::SPACE_12);
                    ui.horizontal_wrapped(|ui| {
                        stat(ui, p, "速度", &util::format_speed(app.speed.speed()));
                        stat(
                            ui,
                            p,
                            "累计下载",
                            &util::format_bytes(bcl_kernel::stats::DOWNLOAD.bytes()),
                        );
                        stat(ui, p, "已用时", &util::format_duration(job.task.elapsed()));
                        stat(ui, p, "剩余", &remaining(&job.task, progress));
                    });

                    let history = app.speed.history().to_vec();
                    if history.len() > 1 {
                        ui.add_space(theme::SPACE_12);
                        widgets::sparkline(ui, p, &history, 48.0, p.primary);
                    }
                }

                if let Some(result) = &job.result {
                    ui.add_space(theme::SPACE_8);
                    match result {
                        Ok(text) => widgets::status_line(ui, p, true, text),
                        Err(e) => widgets::status_line(ui, p, false, e),
                    }
                }

                ui.add_space(theme::SPACE_12);
                ui.horizontal(|ui| {
                    if job.result.is_some() {
                        if matches!(&job.result, Some(Err(_)))
                            && widgets::primary_button(ui, p, "重试").clicked()
                        {
                            retry = Some(i);
                        }
                        if widgets::ghost_button(ui, p, "移除").clicked() {
                            cancel = Some(i);
                        }
                    } else if queued {
                        if widgets::ghost_button(ui, p, "取消排队").clicked() {
                            cancel = Some(i);
                        }
                    } else if widgets::danger_button(ui, p, "取消任务").clicked() {
                        cancel = Some(i);
                    }
                });
            });
            widgets::v_gap(ui);
        }

        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, p, "返回下载页").clicked() {
                open_download = true;
            }
            if widgets::ghost_button(ui, p, "清除已结束").clicked() {
                clear_done = true;
            }
        });

        ui.add_space(theme::SPACE_12);
        widgets::card(ui, p, |ui| {
            ui.label(
                RichText::new("后台日志")
                    .size(theme::FONT_CAPTION)
                    .strong()
                    .color(p.text),
            );
            ui.add_space(theme::SPACE_8);
            widgets::log_view(ui, p, &app.log, 200.0, "task-log");
        });
    });

    if let Some(i) = retry {
        app.retry_task(i);
    }
    if let Some(i) = cancel {
        app.cancel_task(i);
    }
    if clear_done {
        app.clear_finished_tasks();
    }
    if open_download {
        app.page = Page::Download;
    }
}

/// 一行小统计：上方淡色标签 + 下方数值。固定列宽，四列对齐。
fn stat(ui: &mut egui::Ui, p: Palette, label: &str, value: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(132.0, 38.0),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_min_width(132.0);
            ui.label(
                RichText::new(label)
                    .size(theme::FONT_CAPTION)
                    .color(p.text_faint),
            );
            ui.add_space(theme::SPACE_4);
            ui.label(
                RichText::new(value)
                    .size(theme::FONT_BODY)
                    .strong()
                    .color(p.text),
            );
        },
    );
    ui.add_space(theme::SPACE_8);
}

/// 按已完成比例推算剩余时间；进度太小时不猜。
fn remaining(task: &bcl_kernel::loader::Task, progress: f64) -> String {
    let elapsed = task.elapsed().as_secs_f64();
    if !(0.03..0.999).contains(&progress) || elapsed < 1.5 {
        return "—".to_string();
    }
    let secs = elapsed * (1.0 - progress) / progress;
    util::format_duration(std::time::Duration::from_secs_f64(secs))
}
