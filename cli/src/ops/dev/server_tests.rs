use super::*;

#[test]
fn dev_binds_loopback_by_default_and_checks_peers_on_the_wildcard_listener() {
    let private = Ipv4Addr::new(172, 31, 0, 1);
    let link_local = Ipv4Addr::new(169, 254, 1, 2);
    let public = Ipv4Addr::new(172, 32, 0, 1);
    for lan in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let server = DevServer::bind(dir.path().into(), Some(0), lan).unwrap();
        let bound = server.bound;
        assert_eq!(bound.ip().is_loopback(), !lan);
        if lan {
            assert!(bound.ip().is_unspecified());
            assert!(accepts_peer(bound, Ipv4Addr::LOCALHOST.into()));
            assert!(accepts_peer(bound, private.into()));
            assert!(accepts_peer(bound, link_local.into()));
            assert!(!accepts_peer(bound, public.into()));
        }
    }
}

#[test]
fn lan_dev_accepts_an_implicit_port_only_for_http_port_80() {
    let ip = Ipv4Addr::new(192, 168, 1, 20);
    let mut bound = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 80));
    assert_eq!(dev_host(bound, &ip.to_string()), Some(ip.into()));
    assert_eq!(origin_host(bound, &format!("http://{ip}")), Some(ip.into()));
    assert_eq!(dev_host(bound, &format!("{ip}:80")), Some(ip.into()));
    assert_eq!(dev_host(bound, &format!("{ip}:81")), None);
    bound.set_port(8765);
    assert_eq!(dev_host(bound, &ip.to_string()), None);
}
