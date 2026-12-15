use super::*;

#[test]
fn manual_counts_before_merging_and_emits_both_families() {
    let list = "\n192.0.2.3/25\n192.0.2.128/255.255.255.128\n192.0.2.7\n192.0.2.3/25\n2001:db8::1\ninvalid\n192.0.2.0/33";
    let report = analyze(list, "", false, || Ok(())).unwrap();
    assert_eq!(report.ipv4, "192.0.2.0/24");
    assert_eq!((report.count_v4, report.count_out), (4, 1));
    assert_eq!((report.invalid, report.first_invalid), (2, 7));
    assert_eq!(report.count_v6, 1);
    assert_eq!(report.ipv6, "2001:db8::1/128");
}

#[test]
fn groups_respect_alignment_gaps_and_end_of_address_space() {
    let list = "192.0.2.1\n192.0.2.2\n192.0.2.3\n192.0.2.5\n255.255.255.254/23";
    let report = analyze(list, "", true, || Ok(())).unwrap();
    assert_eq!(
        report.ipv4,
        "192.0.2.1/32\n192.0.2.2/31\n192.0.2.5/32\n255.255.254.0/23"
    );
    let report = analyze(list, "", false, || Ok(())).unwrap();
    assert!(report.ipv4.ends_with("255.255.254.0/24\n255.255.255.0/24"));
    assert_eq!(report.count_out, 5);
}

#[test]
fn imported_routes_are_bound_to_their_origin_and_source() {
    let routes = "route: 198.51.100.0/24\ndescr: Other\norigin: AS64501\n\nroute: 192.0.2.1/24\ndescr: Example A\norigin: AS64500\nroute6: 2001:db8:3::a/48\norigin: AS64500\n\nroute: 203.0.113.0/24\n\n64500 2001:db8:2::/48 Example B\nAS64501 2001:db8::/32";
    let report = analyze(routes, " as064500 ", false, || Ok(())).unwrap();
    assert_eq!(report.asn, "AS64500");
    assert_eq!(report.description, "Example A");
    assert_eq!(report.ipv4, "192.0.2.0/24");
    assert_eq!(report.ipv6, "2001:db8:2::/48\n2001:db8:3::/48");
    assert_eq!((report.invalid, report.first_invalid), (1, 11));
    let absent = analyze("AS64501 192.0.2.0/24", "64500", false, || Ok(())).unwrap();
    assert_eq!((absent.count_v4, absent.invalid), (0, 0));
    for id in ["aS+1", "AS", "AS4294967296", "AS12\nAS13"] {
        assert_eq!(
            analyze(routes, id, true, || Ok(())).unwrap_err().key,
            "asn.bad_asn"
        );
    }
}

#[test]
fn wide_networks_are_bounded_and_can_be_cancelled_while_splitting() {
    let all = "0.0.0.0/0";
    assert_eq!(analyze(all, "", true, || Ok(())).unwrap().ipv4, all);
    assert_eq!(
        analyze(all, "", false, || Ok(())).unwrap_err().key,
        "asn.too_many"
    );
    let calls = std::cell::Cell::new(0);
    let error = analyze(all, "", false, || {
        calls.set(calls.get() + 1);
        if calls.get() >= 3 {
            Err(Issue::new("tool.cancelled"))
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert_eq!(error.key, "tool.cancelled");
}
