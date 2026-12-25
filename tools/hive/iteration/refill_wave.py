from agents import *
body=(I/'ready-v1.txt').read_text()
compact=body[body.index('    def claim(self)'):]
red=[line.split(' (test_')[0] for line in (I/'logs/ready-red.log').read_text().splitlines() if line.startswith('FAIL')]
rules='保留事务独占、租约心跳、旧 token 结果拒绝、成败留痕，不执行模型输出。只输出 {"summary":"诊断","fix":"最小修改或代码","test":"验证"}，不超过240字。'
jobs=[('scheduler','develop','依赖解除后，回填已有线程池而非直接退出，使用本地单调度者管理 future。'),('crash','review','同库不同批次异常退出后，已过期 lease 如何避免占用其他任务的写锁。'),('terminal','test','对并发下依赖阻塞/重试及失败传递设计可复验测试。')]
with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
 list(pool.map(lambda row:task('refill-'+row[0],row[1],row[2]+rules,str(red)+compact),jobs))
