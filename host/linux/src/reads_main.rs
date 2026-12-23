exact_linux::desktop_main!(exact_linux::desktop::run::<false, _>(
    exact_linux_api::Provider::Reads,
    |_| { exact_linux::reads::Reads::open() }
));
