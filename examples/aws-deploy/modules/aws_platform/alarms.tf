# Alarms with no actions until alarm_actions names an SNS topic. They show up in
# CloudWatch and do not page anyone by themselves.

resource "aws_cloudwatch_metric_alarm" "alb_target_5xx" {
  alarm_name          = "${var.name}-alb-target-5xx"
  alarm_description   = "ALB target 5xx responses"
  namespace           = "AWS/ApplicationELB"
  metric_name         = "HTTPCode_Target_5XX_Count"
  statistic           = "Sum"
  threshold           = 5
  evaluation_periods  = 2
  period              = 60
  treat_missing_data  = "notBreaching"
  comparison_operator = "GreaterThanThreshold"
  alarm_actions       = var.alarm_actions

  dimensions = {
    LoadBalancer = aws_lb.this.arn_suffix
  }
}

resource "aws_cloudwatch_metric_alarm" "unhealthy_hosts" {
  alarm_name          = "${var.name}-unhealthy-hosts"
  alarm_description   = "ALB targets failing /healthz"
  namespace           = "AWS/ApplicationELB"
  metric_name         = "UnHealthyHostCount"
  statistic           = "Maximum"
  threshold           = 0
  evaluation_periods  = 2
  period              = 60
  treat_missing_data  = "notBreaching"
  comparison_operator = "GreaterThanThreshold"
  alarm_actions       = var.alarm_actions

  dimensions = {
    LoadBalancer = aws_lb.this.arn_suffix
    TargetGroup  = aws_lb_target_group.app.arn_suffix
  }
}

resource "aws_cloudwatch_metric_alarm" "rds_cpu" {
  alarm_name          = "${var.name}-rds-cpu"
  alarm_description   = "RDS CPU utilization"
  namespace           = "AWS/RDS"
  metric_name         = "CPUUtilization"
  statistic           = "Average"
  threshold           = 80
  evaluation_periods  = 2
  period              = 60
  treat_missing_data  = "notBreaching"
  comparison_operator = "GreaterThanThreshold"
  alarm_actions       = var.alarm_actions

  dimensions = {
    DBInstanceIdentifier = aws_db_instance.this.identifier
  }
}

resource "aws_cloudwatch_metric_alarm" "queue_depth" {
  alarm_name          = "${var.name}-events-queue-depth"
  alarm_description   = "Visible messages on the events queue"
  namespace           = "AWS/SQS"
  metric_name         = "ApproximateNumberOfMessagesVisible"
  statistic           = "Maximum"
  threshold           = 100
  evaluation_periods  = 2
  period              = 60
  treat_missing_data  = "notBreaching"
  comparison_operator = "GreaterThanThreshold"
  alarm_actions       = var.alarm_actions

  dimensions = {
    QueueName = module.messaging.queue_name
  }
}

resource "aws_cloudwatch_metric_alarm" "dlq_depth" {
  alarm_name          = "${var.name}-events-dlq"
  alarm_description   = "Messages on the events dead-letter queue"
  namespace           = "AWS/SQS"
  metric_name         = "ApproximateNumberOfMessagesVisible"
  statistic           = "Maximum"
  threshold           = 0
  evaluation_periods  = 1
  period              = 60
  treat_missing_data  = "notBreaching"
  comparison_operator = "GreaterThanThreshold"
  alarm_actions       = var.alarm_actions

  dimensions = {
    QueueName = module.messaging.dlq_name
  }
}
