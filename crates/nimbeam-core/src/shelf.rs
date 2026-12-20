use crate::*;

impl Stage {
    pub fn delete(&mut self, dir: &str, id: u64) -> bool {
        if self.busy(id) {
            return false;
        }
        let Some(i) = self.find(id) else { return false };
        let path = format!("{dir}/{id}.json");
        if verify_thread(&path, id).is_err() || std::fs::remove_file(path).is_err() {
            return false;
        }
        self.threads.remove(i);
        self.saves.retain(|saved| *saved != id);
        true
    }
}
