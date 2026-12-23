exact_linux::desktop_main!(exact_linux::desktop::run::<true, _>(
    exact_linux_api::MotionWindow::Commands.presenter(true),
    |_| Ok(()),
));
