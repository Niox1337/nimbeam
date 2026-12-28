use crate::*;

impl Stage {
    pub fn delete(&mut self, dir: &str, id: u64) -> bool {
        if self.busy(id) {
            return false;
        }
        let Some(i) = self.find(id) else { return false };
        let path = format!("{dir}/{id}.json");
        let remove = || verify_thread(&path, id).and_then(|_| std::fs::remove_file(&path));
        if alone(dir, id, remove).is_err() {
            return false;
        }
        forget_listed(dir, id);
        self.threads.remove(i);
        self.saves.retain(|saved| *saved != id);
        true
    }
}
