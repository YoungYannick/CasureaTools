use crate::tools::{Issue, TEXT_LIMIT};
use std::{
    fmt::Write,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

pub(super) const MAX_LINES: usize = 65_536;

#[derive(Debug, Default)]
pub(super) struct Summary {
    pub asn: String,
    pub description: String,
    pub count_v4: usize,
    pub count_v6: usize,
    pub count_out: usize,
    pub invalid: usize,
    pub first_invalid: usize,
    pub ipv4: String,
    pub ipv6: String,
}

pub(super) fn number(value: &str) -> Option<u32> {
    let digits = match value.split_at_checked(2) {
        Some((prefix, digits)) if prefix.eq_ignore_ascii_case("AS") => digits,
        _ => value,
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn network(raw: &str) -> Option<(IpAddr, u32)> {
    let (address, prefix) = match raw.split_once('/') {
        Some((address, suffix)) if suffix.bytes().all(|b| b.is_ascii_digit()) => {
            (address.parse::<IpAddr>().ok()?, suffix.parse().ok()?)
        }
        Some((address, suffix)) => {
            // 按原工具同时接受 IPv4 点分掩码及反掩码
            let mut mask = u32::from(suffix.parse::<Ipv4Addr>().ok()?);
            if mask != 0 && mask.leading_zeros() > 0 {
                mask = !mask;
            }
            if mask.leading_ones() + mask.trailing_zeros() != 32 {
                return None;
            }
            (IpAddr::V4(address.parse().ok()?), mask.leading_ones())
        }
        None => {
            let addr = raw.parse::<IpAddr>().ok()?;
            (addr, if addr.is_ipv4() { 32 } else { 128 })
        }
    };
    let base = match address {
        IpAddr::V4(ip) if prefix <= 32 => {
            IpAddr::V4((u32::from(ip) & !u32::MAX.checked_shr(prefix).unwrap_or(0)).into())
        }
        IpAddr::V6(ip) if prefix <= 128 => {
            IpAddr::V6((u128::from(ip) & !u128::MAX.checked_shr(prefix).unwrap_or(0)).into())
        }
        _ => return None,
    };
    Some((base, prefix))
}

#[derive(Default)]
pub(super) struct Routes {
    report: Summary,
    v4: Vec<(u64, u64)>,
    v6: Vec<(Ipv6Addr, u32)>,
}

impl Routes {
    pub(super) fn announced(
        id: u32,
        description: String,
        prefixes: impl Iterator<Item = String>,
    ) -> Result<Self, Issue> {
        let mut routes = Self::default();
        routes.report.asn = format!("AS{id}");
        routes.report.description = description;
        for (i, prefix) in prefixes.enumerate() {
            routes.push(i + 1, &prefix, None, "");
            if routes.report.invalid != 0 {
                return Err(Issue::new("asn.response"));
            }
        }
        Ok(routes)
    }

    fn skip(&mut self, line: usize) {
        if self.report.invalid == 0 {
            self.report.first_invalid = line;
        }
        self.report.invalid += 1;
    }

    fn push(&mut self, line: usize, raw: &str, ipv6: Option<bool>, desc: &str) {
        let Some((addr, len)) = network(raw) else {
            return self.skip(line);
        };
        if ipv6.is_some_and(|v| v != addr.is_ipv6()) {
            return self.skip(line);
        }
        match addr {
            IpAddr::V4(addr) => {
                // 用半开区间保存地址范围，末端可能达到 2^32
                let start = u64::from(u32::from(addr));
                self.v4.push((start, start + (1_u64 << (32 - len))));
            }
            IpAddr::V6(addr) => {
                self.report.count_v6 += 1;
                if !self.report.asn.is_empty() {
                    self.v6.push((addr, len));
                }
            }
        }
        if self.report.description.is_empty() {
            self.report.description = desc.to_owned();
        }
    }

    pub(super) fn summarize(
        &self,
        large: bool,
        check: &impl Fn() -> Result<(), Issue>,
    ) -> Result<Summary, Issue> {
        let mut report = Summary {
            asn: self.report.asn.clone(),
            description: self.report.description.clone(),
            count_v6: self.report.count_v6,
            invalid: self.report.invalid,
            first_invalid: self.report.first_invalid,
            ..Summary::default()
        };
        report.count_v4 = self.v4.len();
        let mut v4 = self.v4.clone();
        v4.sort_unstable();
        let mut ranges = v4.into_iter().peekable();
        while let Some((mut start, mut end)) = ranges.next() {
            while let Some((_, next)) = ranges.next_if(|&(next, _)| next <= end) {
                end = end.max(next);
            }
            // 从左端取对齐且不越界的最大网段，普通模式下一个网段至多含 256 个地址
            while start < end {
                if report.count_out >= MAX_LINES {
                    return Err(Issue::new("asn.too_many"));
                }
                if report.count_out.is_multiple_of(512) {
                    check()?;
                }
                let bits = start
                    .trailing_zeros()
                    .min((end - start).ilog2())
                    .min(if large { 32 } else { 8 });
                writeln!(
                    report.ipv4,
                    "{}/{}",
                    Ipv4Addr::from(start as u32),
                    32 - bits
                )
                .unwrap();
                report.count_out += 1;
                start += 1_u64 << bits;
            }
        }
        let mut v6 = self.v6.clone();
        v6.sort_unstable();
        for (i, (addr, len)) in v6.into_iter().enumerate() {
            if i.is_multiple_of(512) {
                check()?;
            }
            writeln!(report.ipv6, "{addr}/{len}").unwrap();
        }
        report.ipv4.pop();
        report.ipv6.pop();
        Ok(report)
    }
}

#[derive(Default)]
struct Object<'a> {
    route: Option<(usize, &'a str, bool)>,
    origin: Option<u32>,
    description: &'a str,
}

impl Object<'_> {
    fn finish(&mut self, routes: &mut Routes, wanted: u32) {
        if let Some((line, value, ipv6)) = self.route {
            match self.origin {
                Some(id) if id == wanted => routes.push(line, value, Some(ipv6), self.description),
                None => routes.skip(line),
                _ => (),
            }
        }
        *self = Self::default();
    }
}

pub(super) fn analyze(
    text: &str,
    asn: &str,
    large: bool,
    check: impl Fn() -> Result<(), Issue>,
) -> Result<Summary, Issue> {
    let asn = asn.trim();
    let wanted = if asn.is_empty() {
        None
    } else {
        Some(number(asn).ok_or_else(|| Issue::new("asn.bad_asn"))?)
    };
    if text.len() > TEXT_LIMIT {
        return Err(Issue::new("tool.limit"));
    }
    if text.trim().is_empty() {
        return Err(Issue::new(if wanted.is_some() {
            "asn.need_routes"
        } else {
            "asn.need_list"
        }));
    }
    let mut routes = Routes::default();
    if let Some(id) = wanted {
        routes.report.asn = format!("AS{id}");
    }
    let mut object = Object::default();
    for (i, raw) in text.lines().enumerate() {
        if i >= MAX_LINES {
            return Err(Issue::new("asn.long_list"));
        }
        if i.is_multiple_of(512) {
            check()?;
        }
        let line = raw.trim();
        let Some(id) = wanted else {
            if !line.is_empty() {
                routes.push(i + 1, line, None, "");
            }
            continue;
        };
        if line.is_empty() {
            object.finish(&mut routes, id);
        } else if line.starts_with(['#', '%']) {
            continue;
        } else if let Some((key, value)) = line.split_once(':')
            && !key.trim().contains(char::is_whitespace)
        {
            // 本地 RADB 文本按路由对象核对 origin，禁止混入前后对象的字段
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "route" | "route6" => {
                    if object.route.is_some() {
                        object.finish(&mut routes, id);
                    }
                    object.route = Some((i + 1, value, key.trim().ends_with('6')));
                }
                "origin" => object.origin = number(value),
                "descr" if object.description.is_empty() => object.description = value,
                _ => (),
            }
        } else {
            object.finish(&mut routes, id);
            let mut fields = line.split_whitespace();
            match (fields.next().and_then(number), fields.next()) {
                (Some(n), Some(cidr)) if n == id => {
                    let description = line.split_once(cidr).unwrap().1.trim();
                    routes.push(i + 1, cidr, None, description);
                }
                (Some(_), Some(_)) => (),
                _ => routes.skip(i + 1),
            }
        }
    }
    if let Some(id) = wanted {
        object.finish(&mut routes, id);
    }
    routes.summarize(large, &check)
}
