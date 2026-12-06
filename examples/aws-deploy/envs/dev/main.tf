# AWS platform for this environment. State is the S3 backend (partial config; see
# backend.hcl.example). Do not apply until Justin has reviewed a plan. Do not also
# apply examples/aws-deploy/terraform: that root would create a second copy.
module "platform" {
  source = "../../modules/aws_platform"

  name                    = var.name
  aws_region              = var.aws_region
  alb_ingress_cidrs       = var.alb_ingress_cidrs
  image_tag               = var.image_tag
  certificate_arn         = var.certificate_arn
  vpc_cidr                = var.vpc_cidr
  desired_count           = var.desired_count
  task_cpu                = var.task_cpu
  task_memory             = var.task_memory
  db_instance_class       = var.db_instance_class
  db_engine_version       = var.db_engine_version
  db_allocated_storage    = var.db_allocated_storage
  db_multi_az             = var.db_multi_az
  db_deletion_protection  = var.db_deletion_protection
  db_skip_final_snapshot  = var.db_skip_final_snapshot
  log_retention_days      = var.log_retention_days
  rust_log                = var.rust_log
  allow_destroy_with_data = var.allow_destroy_with_data
  alb_idle_timeout        = var.alb_idle_timeout
  alarm_actions           = var.alarm_actions
}
