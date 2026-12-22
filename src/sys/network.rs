use windows::Win32::NetworkManagement::IpHelper::{GetExtendedUdpTable, MIB_UDPTABLE_OWNER_PID, UDP_TABLE_OWNER_PID};
use windows::Win32::Networking::WinSock::AF_INET;

/// Sunshine sends video and audio over UDP ports 47998 to 48000 while someone
/// is streaming, and has nothing open on them otherwise.
pub fn sunshine_is_streaming() -> bool {
    unsafe {
        let mut size = 0u32;
        GetExtendedUdpTable(None, &mut size, false, u32::from(AF_INET.0), UDP_TABLE_OWNER_PID, 0);
        if size == 0 {
            return false;
        }
        // u32 storage keeps the table aligned.
        let mut buffer = vec![0u32; (size as usize).div_ceil(4) + 4];
        let mut size = (buffer.len() * 4) as u32;
        if GetExtendedUdpTable(Some(buffer.as_mut_ptr().cast()), &mut size, false, u32::from(AF_INET.0), UDP_TABLE_OWNER_PID, 0) != 0 {
            return false;
        }
        let table = &*(buffer.as_ptr().cast::<MIB_UDPTABLE_OWNER_PID>());
        let rows = std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize);
        rows.iter().any(|row| {
            // The port is stored in network byte order in the low 16 bits.
            let port = u16::from_be(row.dwLocalPort as u16);
            (47998..=48000).contains(&port)
        })
    }
}
